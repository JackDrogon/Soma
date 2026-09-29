pub use crate::app::server_client::Client;
use crate::app::server_client::{
    server_client_detach, server_client_how_many, server_client_suspend, server_client_unref,
};
pub use crate::format::FormatTree;
use crate::format::draw::format_draw;
use crate::format::{format_single as expand_single, format_true};
pub use crate::mux::session::Session;
use crate::mux::window::{
    ModeCtx, ModeInitArgs, ModeKeyArgs, ModeStateScreen, WindowModeDescriptor, window_pane_last_first,
    window_pane_reset_mode,
};
pub use crate::mux::window::{Pane, Window};
pub use crate::process::proc::MessageType;
use crate::terminal::grid::{Cell, grid_default_cell};
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_cursormove, screen_write_fast_copy, screen_write_hline, screen_write_preview_rows,
    screen_write_vline,
};
use crate::terminal::style::style_apply;
use crate::terminal::tty_term::TermFlags;
pub use crate::ui::menu::{BoxLines, MenuItem};
use crate::ui::mode_tree::{ModePane, ModeTree, TreeItem, TreeMode};
use crate::ui::sort::sort_get_clients;
pub use crate::ui::sort::{SortCriteria, SortOrder};
use crate::ui::status::{status_at_line, status_line_size};
use bstr::{BStr, BString, ByteSlice};
use std::{ffi::CStr, ptr, rc::Rc};

pub use crate::config::key_string::Key;
use crate::platform::libc_bindings::memcpy;

macro_rules! c_bytes {
    ($value:expr) => {
        CStr::from_ptr($value).to_bytes()
    };
}

pub struct ClientModeState {
    pub(crate) pane: ModePane,
    pub tree: ModeTree,
    pub format: BString,
    pub key_format: BString,
    pub command: BString,
    pub hide_preview_this_pane: i32,
    pub preview_is_info: i32,
}

impl ClientModeState {
    fn pane(&self) -> *mut Pane {
        self.pane
            .resolve()
    }
}

impl ModeStateScreen for ClientModeState {
    fn mode_screen(&mut self) -> ptr::NonNull<Screen> {
        self.tree
            .screen_pointer()
    }
}

pub struct ClientModeItem {
    pub c: *mut Client,
}

impl Drop for ClientModeItem {
    fn drop(&mut self) {
        unsafe {
            server_client_unref(self.c);
        }
    }
}

pub const FORMAT_NONE: i32 = 0 as i32;
pub const WINDOW_CLIENT_DEFAULT_COMMAND: &CStr = c"detach-client -t '%%'";
pub const WINDOW_CLIENT_DEFAULT_FORMAT: &CStr =
    c"#[fg=themelightgrey]#{t/p:client_activity}: session #[default]#{session_name}";
pub const WINDOW_CLIENT_DEFAULT_KEY_FORMAT: &CStr =
    c"#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}";
const WINDOW_CLIENT_INFO_LINES: [*const ::core::ffi::c_char; 23] = [
    b"#[fg=themelightgrey]Client Name   #[#{E:tree-mode-border-style},acs]x#[default] #{client_name} #[fg=themelightgrey]#[fg=themelightgrey](PID #{client_pid})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Session       #[#{E:tree-mode-border-style},acs]x#[default] #{session_name}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Attach Time   #[#{E:tree-mode-border-style},acs]x#[default] #{t:client_created} #[fg=themelightgrey](#{t/r:client_created})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Activity Time #[#{E:tree-mode-border-style},acs]x#[default] #{t:client_activity} #[fg=themelightgrey](#{t/r:client_activity})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Terminal Type #[#{E:tree-mode-border-style},acs]x#[default] #{?client_termtype,#{client_termtype},Unknown}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]TERM          #[#{E:tree-mode-border-style},acs]x#[default] #{client_termname}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Size          #[#{E:tree-mode-border-style},acs]x#[default] #{client_width}x#{client_height} #[fg=themelightgrey](cell #{client_cell_width}x#{client_cell_height})#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Bytes Written #[#{E:tree-mode-border-style},acs]x#[default] #{client_written} #[fg=themelightgrey](#{client_discarded} discarded)#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]Features      #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:256},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:256}}#[default] #{?#{I/f:RGB},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:RGB}}#[default] #{?#{I/f:bpaste},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:bpaste}}#[default] #{?#{I/f:ccolour},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:ccolour}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:clipboard},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:clipboard}}#[default] #{?#{I/f:cstyle},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:cstyle}}#[default] #{?#{I/f:extkeys},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:extkeys}}#[default] #{?#{I/f:focus},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:focus}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:hyperlinks},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:hyperlinks}}#[default] #{?#{I/f:ignorefkeys},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:ignorefkeys}}#[default] #{?#{I/f:margins},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:margins}}#[default] #{?#{I/f:mouse},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:mouse}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:osc7},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:osc7}}#[default] #{?#{I/f:overline},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:overline}}#[default] #{?#{I/f:progressbar},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:progressbar}}#[default] #{?#{I/f:rectfill},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:rectfill}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:sixel},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:sixel}}#[default] #{?#{I/f:strikethrough},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:strikethrough}}#[default] #{?#{I/f:sync},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:sync}}#[default] #{?#{I/f:title},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:title}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"              #[#{E:tree-mode-border-style},acs]x#[default] #{?#{I/f:usstyle},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:usstyle}}#[default] #{?#{I/f:utf8},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:utf8}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[#{E:tree-mode-border-style},acs]qqqqqqqqqqqqqqn#{R:q,#{window_width}}#[default]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]prefix        #[#{E:tree-mode-border-style},acs]x#[default] #{prefix}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]mouse         #[#{E:tree-mode-border-style},acs]x#[default] #{?mouse,#{?#{I/c:kmous},,#[fg=themered]}on,#[fg=themelightgrey]off} #{?#{I/c:kmous},,#[align=right]unavailable: [kmous] missing}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]set-clipboard #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{set-clipboard},off},#{?#{I/c:Ms},,#[fg=themered]}#{set-clipboard},#[fg=themelightgrey]off} #{?#{I/c:Ms},,#[align=right]unavailable: [Ms] #{?clipboard_invalid,invalid,missing}}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]get-clipboard #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{get-clipboard},off},#{?#{I/c:Ms},,#[fg=themered]}#{get-clipboard},#[fg=themelightgrey]off} #{?#{I/c:Ms},,#[align=right]unavailable: [Ms] #{?clipboard_invalid,invalid,missing}}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]focus-events  #[#{E:tree-mode-border-style},acs]x#[default] #{?focus-events,#{?#{I/f:focus},,#[fg=themered]}on,#[fg=themelightgrey]off} #{?#{I/f:focus},,#[align=right]unavailable: [Enfcs] or [Dcfcs] missing}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]extended-keys #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{extended-keys},off},#{?#{I/f:extkeys},,#[fg=themered]}#{extended-keys},#[fg=themelightgrey]off} #{?#{I/f:extkeys},,#[align=right]unavailable: [Eneks] or [Dseks] missing}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]set-titles    #[#{E:tree-mode-border-style},acs]x#[default] #{?set-titles,on,#[fg=themelightgrey]off}\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]escape-time   #[#{E:tree-mode-border-style},acs]x#[default] #{escape-time} ms\0"
        .as_ptr() as *const ::core::ffi::c_char,
];
const WINDOW_CLIENT_MENU_ITEMS: [MenuItem; 9] = [
    MenuItem {
        name: b"Detach\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('d'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"Detach Tagged\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('D'),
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
pub static window_client_mode: WindowModeDescriptor = {
    let mut descriptor = WindowModeDescriptor::native(
        c"client-mode",
        Some(c"#[fg=themelightgrey]#{t/p:client_activity}: session #[default]#{session_name}"),
        0,
        window_client_init,
        window_client_mode_teardown,
    );
    descriptor.resize = Some(window_client_mode_resize);
    descriptor.update = Some(window_client_mode_update);
    descriptor.key = Some(window_client_mode_key);
    descriptor
};
static WINDOW_CLIENT_ORDER_SEQUENCE: [SortOrder; 5] = [
    SortOrder::SORT_NAME,
    SortOrder::SORT_SIZE,
    SortOrder::SORT_CREATION,
    SortOrder::SORT_ACTIVITY,
    SortOrder::SORT_END,
];
unsafe fn window_client_build(
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    sort: &mut SortCriteria,
    filter: Option<&BStr>,
) {
    let state = context.state::<ClientModeState>();
    let format = state
        .borrow()
        .format
        .clone();
    for client in sort_get_clients(ptr::from_mut(sort)) {
        if !((*client)
            .session()
            .is_null()
            || (*client)
                .flags
                .intersects(crate::app::server_client::ClientFlags::UNATTACHED))
        {
            crate::app::server_client::server_client_add_ref(&*client);
            let item = Rc::new(ClientModeItem {
                c: client,
            });
            's_71: {
                if let Some(filter) = filter {
                    let expanded_filter = expand_single(
                        (*client)
                            .core_handle
                            .expect("client missing core handle"),
                        None,
                        filter,
                        client,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null_mut(),
                    );
                    if !format_true(&expanded_filter) {
                        break 's_71;
                    }
                }
                let text = expand_single(
                    (*client)
                        .core_handle
                        .expect("client missing core handle"),
                    None,
                    &format,
                    client,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                );
                tree.add(
                    None,
                    TreeItem::Client(Rc::clone(&item)),
                    client.expose_provenance() as u64,
                    (*client).name(),
                    Some(&text),
                    -1,
                );
            }
        }
    }
}
unsafe fn window_client_draw_info(
    item: &ClientModeItem,
    mut ctx: &mut ScreenWriter<'_>,
    mut sx: u32,
    mut sy: u32,
) {
    let mut c: *mut Client = item.c;
    let mut s: *mut Screen = ctx.screen;
    let window_pointer = {
        let listed_client = &*c;
        let session = &*listed_client.session();
        let current_winlink = &*session.current();
        current_winlink.window()
    };
    let window = &*window_pointer;
    let mut gc: Cell = Cell::default();
    let mut cx: u32 = (*s).cursor_x;
    let mut cy: u32 = (*s).cursor_y;
    let mut i: u32 = 0;
    let mut ft = FormatTree::new_with_defaults(
        (*c).core_handle
            .expect("client missing core handle"),
        None,
        c,
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
    );
    let listed_client = &*c;
    let tty = &listed_client.tty;
    let terminal = tty.term();
    if terminal
        .flags
        .contains(TermFlags::INVALID_MS)
    {
        ft.add(b"clipboard_invalid", |message| message.bytes(b"1"));
    } else {
        ft.add(b"clipboard_invalid", |message| message.bytes(b"0"));
    }
    screen_write_cursormove(ctx, Some(cx), Some(cy), false);
    i = 0 as u32;
    while (i as usize) < size_of::<[*const ::core::ffi::c_char; 23]>() / size_of::<*const ::core::ffi::c_char>()
    {
        if i == sy {
            break;
        }
        let format = c_bytes!(WINDOW_CLIENT_INFO_LINES[i as usize]);
        let expanded = ft.expand(format);
        screen_write_cursormove(ctx, Some(cx), Some(cy + i), false);
        format_draw(&mut *ctx, &grid_default_cell, sx, &expanded, None, false);
        i += 1;
    }
    if sx > 14 as u32 && i < sy {
        memcpy(
            &raw mut gc as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            size_of::<Cell>(),
        );
        style_apply(
            &mut gc,
            window
                .model()
                .state()
                .options(window.option_owner()),
            b"tree-mode-border-style\0".as_ptr() as *const ::core::ffi::c_char,
            ptr::null_mut(),
        );
        screen_write_cursormove(ctx, Some(cx + 14), Some(cy + i), false);
        screen_write_vline(ctx, sy - i, 0 as i32, 0 as i32, &raw mut gc);
    }
}
unsafe fn window_client_draw(
    pane: ModePane,
    hide_preview_this_pane: bool,
    preview_is_info: bool,
    item: &ClientModeItem,
    mut ctx: &mut ScreenWriter<'_>,
    mut sx: u32,
    mut sy: u32,
) {
    let mut c: *mut Client = item.c;
    let mut session: *mut Session = (*c).session();
    let mut s: *mut Screen = ctx.screen;
    let mut w: *mut Window = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    let mut gc: Cell = Cell::default();
    let mut cx: u32 = (*s).cursor_x;
    let mut cy: u32 = (*s).cursor_y;
    let mut lines: u32 = 0;
    let mut at: u32 = 0;
    if session.is_null()
        || (*c)
            .flags
            .intersects(crate::app::server_client::ClientFlags::UNATTACHED)
    {
        return;
    }
    if preview_is_info {
        window_client_draw_info(item, ctx, sx, sy);
        return;
    }
    let attached_session = &*session;
    let current_winlink = &*attached_session.current();
    w = current_winlink.window();
    let window = &*w;
    wp = window.active();
    if hide_preview_this_pane && wp == pane.resolve() {
        wp = window_pane_last_first(w);
    }
    lines = status_line_size(c);
    if lines >= sy {
        lines = 0 as u32;
    }
    if status_at_line(c) == 0 as i32 {
        at = lines;
    } else {
        at = 0 as u32;
    }
    screen_write_cursormove(ctx, Some(cx), Some(cy + at), false);
    if !wp.is_null() {
        let preview_rows = sy.checked_sub(2 + lines);
        screen_write_preview_rows(ctx, &raw mut (*wp).base, sx, preview_rows);
    }
    if at != 0 as u32 {
        screen_write_cursormove(ctx, Some(cx), Some(cy + 2), false);
    } else {
        screen_write_cursormove(ctx, Some(cx), Some(cy + sy - 1 - lines), false);
    }
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    style_apply(
        &mut gc,
        window
            .model()
            .state()
            .options(window.option_owner()),
        b"tree-mode-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    screen_write_hline(ctx, sx, 0 as i32, 0 as i32, BoxLines::BOX_LINES_DEFAULT, &raw mut gc);
    if at != 0 as u32 {
        screen_write_cursormove(ctx, Some(cx), Some(cy), false);
    } else {
        screen_write_cursormove(ctx, Some(cx), Some(cy + sy - lines), false);
    }
    screen_write_fast_copy(
        ctx,
        &raw mut (*c)
            .status
            .screen,
        0 as u32,
        0 as u32,
        sx,
        lines,
    );
}
unsafe fn window_client_get_key(key_format: &BStr, item: &ClientModeItem, line: u32) -> Key {
    let mut key = Key::default();
    let client = &*item.c;
    let mut ft = FormatTree::new(
        client
            .core_handle
            .expect("client missing core handle"),
        ptr::null_mut(),
        None,
        FORMAT_NONE,
        0 as i32,
    );
    ft.defaults(item.c, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    ft.add(b"line", |message| write!(message, "{line}"));
    let expanded = ft.expand(key_format);
    key = Key::from_name(&expanded).unwrap_or(Key::UNKNOWN);
    return key;
}
const WINDOW_CLIENT_HELP_LINES: [*const ::core::ffi::c_char; 10] = [
    b"#[fg=themelightgrey]          i #[#{E:tree-mode-border-style},acs]x#[default] Toggle info view\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]      Enter #[#{E:tree-mode-border-style},acs]x#[default] Choose selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Detach selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Detach tagged %1s\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          x #[#{E:tree-mode-border-style},acs]x#[default] Detach selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          X #[#{E:tree-mode-border-style},acs]x#[default] Detach tagged %1s\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          z #[#{E:tree-mode-border-style},acs]x#[default] Suspend selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          Z #[#{E:tree-mode-border-style},acs]x#[default] Suspend tagged %1s\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter\0".as_ptr()
        as *const ::core::ffi::c_char,
    ptr::null(),
];
unsafe fn window_client_init(context: &mut ModeCtx<'_>, mut init: ModeInitArgs<'_>) -> bool {
    let wp = context.pane();
    let arguments = init
        .arguments
        .as_deref();
    let tree = ModeTree::new::<ClientModeState>(context.id(), wp, arguments, WINDOW_CLIENT_MENU_ITEMS.as_ptr());
    let mut state = ClientModeState {
        pane: ModePane::new(&*wp),
        tree: tree.clone(),
        format: BString::default(),
        key_format: BString::default(),
        command: BString::default(),
        hide_preview_this_pane: 0,
        preview_is_info: 0,
    };
    state.hide_preview_this_pane = arguments.is_some_and(|arguments| arguments.flag_count(b'h') != 0) as i32;
    state.preview_is_info = arguments.is_some_and(|arguments| arguments.flag_count(b'i') != 0) as i32;
    state.format = match arguments {
        Some(arguments) if arguments.flag_count(b'F') != 0 => BString::new(
            arguments
                .get(b'F')
                .expect("-F has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_CLIENT_DEFAULT_FORMAT.to_bytes()),
    };
    state.key_format = match arguments {
        Some(arguments) if arguments.flag_count(b'K') != 0 => BString::new(
            arguments
                .get(b'K')
                .expect("-K has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_CLIENT_DEFAULT_KEY_FORMAT.to_bytes()),
    };
    state.command = match arguments {
        Some(arguments) if arguments.count() != 0 => BString::new(
            arguments
                .string(0)
                .expect("first argument exists")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_CLIENT_DEFAULT_COMMAND.to_bytes()),
    };
    let preview_is_info = state.preview_is_info != 0;
    context.install_state(state, false);
    tree.zoom(arguments);
    if preview_is_info {
        tree.set_view_name(b"info");
    } else {
        tree.set_view_name(b"preview");
    }
    tree.rebuild();
    tree.draw();
    true
}

impl TreeMode for ClientModeState {
    fn has_preview() -> bool {
        true
    }

    unsafe fn build(
        context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        sort: &mut SortCriteria,
        _tag: &mut u64,
        filter: Option<&BStr>,
    ) {
        window_client_build(context, tree, sort, filter);
    }

    unsafe fn draw(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        writer: &mut ScreenWriter<'_>,
        width: u32,
        height: u32,
    ) {
        let state = context.state::<ClientModeState>();
        let (pane, hide_preview, preview_is_info) = {
            let state = state.borrow();
            (state.pane, state.hide_preview_this_pane != 0, state.preview_is_info != 0)
        };
        window_client_draw(pane, hide_preview, preview_is_info, &item.client(), writer, width, height);
    }

    unsafe fn key(context: &mut ModeCtx<'_>, _tree: &ModeTree, item: TreeItem, line: u32) -> Option<Key> {
        let state = context.state::<ClientModeState>();
        let key_format = state
            .borrow()
            .key_format
            .clone();
        Some(window_client_get_key(
            key_format
                .as_slice()
                .as_bstr(),
            &item.client(),
            line,
        ))
    }

    fn sort(_context: &mut ModeCtx<'_>, _tree: &ModeTree, sort: &mut SortCriteria) {
        sort.order_seq = WINDOW_CLIENT_ORDER_SEQUENCE
            .as_ptr()
            .cast_mut();
        if sort.order == SortOrder::SORT_END {
            sort.order = WINDOW_CLIENT_ORDER_SEQUENCE[0];
        }
    }

    fn help(
        _context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        width: &mut u32,
        item: &mut *const i8,
    ) -> Option<*mut *const i8> {
        *width = 0;
        *item = c"client".as_ptr();
        Some(
            WINDOW_CLIENT_HELP_LINES
                .as_ptr()
                .cast_mut(),
        )
    }
}
unsafe fn window_client_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let tree = context
        .state::<ClientModeState>()
        .borrow()
        .tree
        .clone();
    tree.close();
}

unsafe fn window_client_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let tree = context
        .state::<ClientModeState>()
        .borrow()
        .tree
        .clone();
    tree.resize(sx, sy);
}

unsafe fn window_client_mode_update(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<ClientModeState>();
    let (tree, pane) = {
        let state = state.borrow();
        (
            state
                .tree
                .clone(),
            state.pane,
        )
    };
    tree.rebuild();
    tree.draw();
    (*pane.resolve())
        .flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
}

unsafe fn window_client_mode_key(context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    let client = context.client_pointer(arguments.client);
    let mut key = arguments.key;
    let pane = context.pane();
    let state = context.state::<ClientModeState>();
    let (tree, command) = {
        let state = state.borrow();
        (
            state
                .tree
                .clone(),
            state
                .command
                .clone(),
        )
    };
    let detach = |item: &Rc<ClientModeItem>, key: Key| {
        if Rc::ptr_eq(
            item,
            &tree
                .current_item()
                .client(),
        ) {
            tree.down(false);
        }
        if key == Key::from_char('d') || key == Key::from_char('D') {
            server_client_detach(item.c, MessageType::MSG_DETACH);
        } else if key == Key::from_char('x') || key == Key::from_char('X') {
            server_client_detach(item.c, MessageType::MSG_DETACHKILL);
        } else if key == Key::from_char('z') || key == Key::from_char('Z') {
            server_client_suspend(item.c);
        }
    };
    let mut finished = tree.key(client, &mut key, arguments.mouse, None, None);
    match u64::from(key) {
        100 | 120 | 122 => {
            let item = tree
                .current_item()
                .client();
            detach(&item, key);
            tree.rebuild();
        }
        68 | 88 | 90 => {
            tree.each_tagged(|item, _client, key| detach(&item.client(), key), client, key, false);
            tree.rebuild();
        }
        105 => {
            let preview_is_info = {
                let mut state = state.borrow_mut();
                state.preview_is_info = (state.preview_is_info == 0) as i32;
                state.preview_is_info != 0
            };
            if preview_is_info {
                tree.set_view_name(b"info");
            } else {
                tree.set_view_name(b"preview");
            }
            tree.rebuild();
        }
        13 => {
            let item = tree
                .current_item()
                .client();
            ModeTree::run_command(client, None, &command, (*item.c).tty_name());
            finished = true;
        }
        _ => {}
    }
    if finished || server_client_how_many() == 0 {
        window_pane_reset_mode(pane);
    } else {
        tree.draw();
        (*pane)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    }
}

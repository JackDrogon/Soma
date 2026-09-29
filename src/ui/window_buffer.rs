use crate::app::core::{CoreHandle, CoreState};
use crate::app::paste::{paste_free_bytes, paste_get, paste_is_empty, paste_replace_bytes};
pub use crate::app::server_client::Client;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{cmd_find_copy_state, cmd_find_valid_state};
pub use crate::format::FormatTree;
use crate::format::format_true;
pub use crate::mux::session::Session;
pub use crate::mux::spawn::SpawnEditorState;
use crate::mux::spawn::{spawn_cancel_editor, spawn_editor, spawn_get_editor_pid};
use crate::mux::window::{
    ModeCtx, ModeInitArgs, ModeKeyArgs, ModeStateScreen, WindowModeDescriptor, window_pane_reset_mode,
};
pub use crate::mux::window::{Pane, WinLink};
use crate::terminal::grid::{Cell, grid_default_cell};
pub use crate::terminal::screen::Screen;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_box, screen_write_clearcharacter, screen_write_cursormove, screen_write_nputs,
};
use crate::terminal::utf8::strvis_bytes;
use crate::ui::menu::BoxLines;
pub use crate::ui::menu::MenuItem;
use crate::ui::mode_tree::{ModePane, ModeTree, TreeItem, TreeMode};
use crate::ui::sort::sort_get_buffers;
pub use crate::ui::sort::{SortCriteria, SortOrder};
use bstr::{BStr, BString, ByteSlice};
use std::{
    cell::RefCell,
    ffi::CStr,
    ptr,
    rc::{Rc, Weak},
};

pub use crate::config::key_string::Key;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::{free, memcpy, strcasestr, strstr};

pub struct BufferModeState {
    pub(crate) pane: ModePane,
    weak: Weak<RefCell<BufferModeState>>,
    pub fs: FindState,
    pub tree: ModeTree,
    pub editor: Option<Box<SpawnEditorState>>,
    pub command: BString,
    pub format: BString,
    pub key_format: BString,
}

impl BufferModeState {
    fn pane(&self) -> *mut Pane {
        self.pane
            .resolve()
    }
}

impl ModeStateScreen for BufferModeState {
    fn mode_screen(&mut self) -> ptr::NonNull<Screen> {
        self.tree
            .screen_pointer()
    }
}

pub struct BufferModeItem {
    pub name: BString,
    pub order: u32,
    pub size: usize,
}
pub struct BufferEditState {
    core: CoreHandle,
    mode: Weak<RefCell<BufferModeState>>,
    pub name: BString,
    pub order: u32,
}
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_OCTAL, VIS_TAB};
pub const FORMAT_NONE: i32 = 0 as i32;
pub const WINDOW_BUFFER_DEFAULT_COMMAND: &CStr = c"paste-buffer -p -b '%%'";
pub const WINDOW_BUFFER_DEFAULT_FORMAT: &CStr = c"#{t/p:buffer_created}: #{buffer_sample}";
pub const WINDOW_BUFFER_DEFAULT_KEY_FORMAT: &CStr =
    c"#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}";
const WINDOW_BUFFER_MENU_ITEMS: [MenuItem; 12] = [
    MenuItem {
        name: b"Paste\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('p'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"Paste Tagged\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('P'),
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
        name: b"Delete\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('d'),
        command: ptr::null(),
    },
    MenuItem {
        name: b"Delete Tagged\0".as_ptr() as *const ::core::ffi::c_char,
        key: Key::from_char('D'),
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
pub static window_buffer_mode: WindowModeDescriptor = {
    let mut descriptor = WindowModeDescriptor::native(
        c"buffer-mode",
        Some(c"#{t/p:buffer_created}: #{buffer_sample}"),
        0,
        window_buffer_init,
        window_buffer_mode_teardown,
    );
    descriptor.resize = Some(window_buffer_mode_resize);
    descriptor.update = Some(window_buffer_mode_update);
    descriptor.key = Some(window_buffer_mode_key);
    descriptor
};
static WINDOW_BUFFER_ORDER_SEQUENCE: [SortOrder; 4] =
    [SortOrder::SORT_CREATION, SortOrder::SORT_NAME, SortOrder::SORT_SIZE, SortOrder::SORT_END];
unsafe fn window_buffer_build(
    context: &mut ModeCtx<'_>,
    tree: &ModeTree,
    sort: &mut SortCriteria,
    filter: Option<&BStr>,
) {
    let core = context.core();
    let state = context.state::<BufferModeState>();
    let (pane, target, format) = {
        let state = state.borrow();
        (
            state.pane,
            state.fs,
            state
                .format
                .clone(),
        )
    };
    let (mut session, mut winlink, mut target_pane) = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    if cmd_find_valid_state(&target) != 0 {
        session = target.session();
        winlink = target.winlink();
        target_pane = target.pane();
    }
    for buffer in sort_get_buffers(core, ptr::from_mut(sort)) {
        let item = Rc::new(BufferModeItem {
            name: BString::from(buffer.name()),
            order: buffer.order(),
            size: buffer.size(),
        });
        let Some(buffer) = paste_get(core, &item.name) else {
            continue;
        };
        let mode_pane = &*pane.resolve();
        let mut format_tree = FormatTree::new(mode_pane.model(), ptr::null_mut(), None, FORMAT_NONE, 0);
        format_tree.defaults(ptr::null_mut(), session, winlink, target_pane);
        format_tree.defaults_paste_buffer(&buffer);
        if let Some(filter) = filter {
            let expanded_filter = format_tree.expand(filter);
            if !format_true(&expanded_filter) {
                continue;
            }
        }
        let text = format_tree.expand(&format);
        tree.add(None, TreeItem::Buffer(Rc::clone(&item)), item.order as u64, &item.name, Some(&text), -1);
    }
}
unsafe fn window_buffer_draw(
    core: &CoreState,
    item: &BufferModeItem,
    mut ctx: &mut ScreenWriter<'_>,
    mut sx: u32,
    mut sy: u32,
) {
    let mut pdata: *const ::core::ffi::c_char = ptr::null();
    let mut start: *const ::core::ffi::c_char = ptr::null();
    let mut end: *const ::core::ffi::c_char = ptr::null();
    let mut psize: usize = 0;
    let mut i: u32 = 0;
    let writer = &*ctx;
    let screen = &*writer.screen;
    let mut cx: u32 = screen.cursor_x;
    let mut cy: u32 = screen.cursor_y;
    let Some(buffer) = paste_get(core, &item.name) else {
        return;
    };
    psize = buffer.size();
    end = buffer
        .data()
        .as_ptr()
        .cast();
    pdata = end;
    i = 0 as u32;
    while i < sy {
        start = end;
        while end != pdata.offset(psize as isize) && *end as i32 != '\n' as i32 {
            end = end.offset(1);
        }
        let line = std::slice::from_raw_parts(start.cast(), end.offset_from(start) as usize);
        let escaped = strvis_bytes(line, VIS_OCTAL | VIS_CSTYLE | VIS_TAB);
        if !escaped.is_empty() {
            screen_write_cursormove(ctx, Some(cx), Some(cy + i), false);
            screen_write_nputs(ctx, sx as isize, &raw const grid_default_cell, |out| out.bytes(&escaped));
        }
        if end == pdata.offset(psize as isize) {
            break;
        }
        end = end.offset(1);
        i += 1;
    }
}
fn window_buffer_find(data: &[u8], find: &[u8], ignore_case: bool) -> bool {
    if find.is_empty() || data.len() < find.len() {
        return false;
    }
    data.windows(find.len())
        .any(|window| {
            window
                .iter()
                .zip(find)
                .all(|(left, right)| left == right || ignore_case && left.eq_ignore_ascii_case(right))
        })
}
unsafe fn window_buffer_search(core: &CoreState, item: &BufferModeItem, search: &BStr, mut icase: i32) -> i32 {
    let search_string = build_c_string_or_fatal(|value| value.bytes(search));
    let Some(buffer) = paste_get(core, &item.name) else {
        return 0 as i32;
    };
    let item_name = build_c_string_or_fatal(|value| value.bytes(&item.name));
    if icase != 0 {
        if !strcasestr(item_name.as_ptr(), search_string.as_ptr()).is_null() {
            return 1 as i32;
        }
        return window_buffer_find(buffer.data(), search, true) as i32;
    } else {
        if !(strstr(item_name.as_ptr(), search_string.as_ptr()) as *const ::core::ffi::c_char).is_null() {
            return 1 as i32;
        }
        return window_buffer_find(buffer.data(), search, false) as i32;
    };
}
unsafe fn window_buffer_get_key(
    core: &CoreState,
    pane: ModePane,
    target: &FindState,
    key_format: &BStr,
    item: &BufferModeItem,
    line: u32,
) -> Key {
    let mut s: *mut Session = ptr::null_mut();
    let mut wl: *mut WinLink = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    let mut key = Key::default();
    if cmd_find_valid_state(target) != 0 {
        s = target.session();
        wl = target.winlink();
        wp = target.pane();
    }
    let Some(buffer) = paste_get(core, &item.name) else {
        return Key::NONE;
    };
    let pane = &*pane.resolve();
    let mut ft = FormatTree::new(pane.model(), ptr::null_mut(), None, FORMAT_NONE, 0 as i32);
    ft.defaults(ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    ft.defaults(ptr::null_mut(), s, wl, wp);
    ft.defaults_paste_buffer(&buffer);
    ft.add(b"line", |message| write!(message, "{line}"));
    let expanded = ft.expand(key_format);
    key = Key::from_name(&expanded).unwrap_or(Key::UNKNOWN);
    return key;
}
fn window_buffer_sort(sort: &mut SortCriteria) {
    sort.order_seq = WINDOW_BUFFER_ORDER_SEQUENCE
        .as_ptr()
        .cast_mut();
    if sort.order == SortOrder::SORT_END {
        sort.order = WINDOW_BUFFER_ORDER_SEQUENCE[0];
    }
}
const WINDOW_BUFFER_HELP_LINES: [*const ::core::ffi::c_char; 8] = [
    b"#[fg=themelightgrey]      Enter #[#{E:tree-mode-border-style},acs]x#[default] Paste selected %1\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          p #[#{E:tree-mode-border-style},acs]x#[default] Paste selected %1\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          P #[#{E:tree-mode-border-style},acs]x#[default] Paste tagged %1s\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Delete selected %1\0"
        .as_ptr() as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Delete tagged %1s\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          e #[#{E:tree-mode-border-style},acs]x#[default] Open %1 in editor\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter\0".as_ptr()
        as *const ::core::ffi::c_char,
    ptr::null(),
];
fn window_buffer_help(
    width: &mut u32,
    item: &mut *const ::core::ffi::c_char,
) -> *mut *const ::core::ffi::c_char {
    *width = 0;
    *item = c"buffer".as_ptr();
    WINDOW_BUFFER_HELP_LINES
        .as_ptr()
        .cast_mut()
}
unsafe fn window_buffer_init(context: &mut ModeCtx<'_>, mut init: ModeInitArgs<'_>) -> bool {
    let wp = context.pane();
    let target = init
        .target
        .expect("choose-buffer mode requires a command target");
    let arguments = init
        .arguments
        .as_deref();
    let tree = ModeTree::new::<BufferModeState>(context.id(), wp, arguments, WINDOW_BUFFER_MENU_ITEMS.as_ptr());
    let mut state = BufferModeState {
        pane: ModePane::new(&*wp),
        weak: Weak::new(),
        fs: FindState::default(),
        tree: tree.clone(),
        editor: None,
        command: BString::default(),
        format: BString::default(),
        key_format: BString::default(),
    };
    cmd_find_copy_state(&mut state.fs, target);
    state.format = match arguments {
        Some(arguments) if arguments.flag_count(b'F') != 0 => BString::new(
            arguments
                .get(b'F')
                .expect("-F has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_BUFFER_DEFAULT_FORMAT.to_bytes()),
    };
    state.key_format = match arguments {
        Some(arguments) if arguments.flag_count(b'K') != 0 => BString::new(
            arguments
                .get(b'K')
                .expect("-K has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_BUFFER_DEFAULT_KEY_FORMAT.to_bytes()),
    };
    state.command = match arguments {
        Some(arguments) if arguments.count() != 0 => BString::new(
            arguments
                .string(0)
                .expect("first argument exists")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_BUFFER_DEFAULT_COMMAND.to_bytes()),
    };
    let state = context.install_state(state, false);
    state
        .borrow_mut()
        .weak = Rc::downgrade(&state);
    tree.zoom(arguments);
    tree.rebuild();
    tree.draw();
    true
}

impl TreeMode for BufferModeState {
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
        window_buffer_build(context, tree, sort, filter);
    }

    unsafe fn draw(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        writer: &mut ScreenWriter<'_>,
        width: u32,
        height: u32,
    ) {
        window_buffer_draw(context.core(), &item.buffer(), writer, width, height);
    }

    unsafe fn search(
        context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        item: TreeItem,
        text: &BStr,
        icase: i32,
    ) -> Option<i32> {
        Some(window_buffer_search(context.core(), &item.buffer(), text, icase))
    }

    unsafe fn key(context: &mut ModeCtx<'_>, _tree: &ModeTree, item: TreeItem, line: u32) -> Option<Key> {
        let state = context.state::<BufferModeState>();
        let (pane, target, key_format) = {
            let state = state.borrow();
            (
                state.pane,
                state.fs,
                state
                    .key_format
                    .clone(),
            )
        };
        Some(window_buffer_get_key(
            context.core(),
            pane,
            &target,
            key_format
                .as_slice()
                .as_bstr(),
            &item.buffer(),
            line,
        ))
    }

    fn sort(_context: &mut ModeCtx<'_>, _tree: &ModeTree, sort: &mut SortCriteria) {
        window_buffer_sort(sort);
    }

    fn help(
        _context: &mut ModeCtx<'_>,
        _tree: &ModeTree,
        width: &mut u32,
        item: &mut *const i8,
    ) -> Option<*mut *const i8> {
        Some(window_buffer_help(width, item))
    }
}
unsafe fn window_buffer_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<BufferModeState>();
    let (tree, editor) = {
        let mut state = state.borrow_mut();
        (
            state
                .tree
                .clone(),
            state
                .editor
                .take(),
        )
    };
    tree.close();
    if let Some(editor) = editor.as_deref() {
        spawn_cancel_editor(Some(editor));
    }
}

unsafe fn window_buffer_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let tree = context
        .state::<BufferModeState>()
        .borrow()
        .tree
        .clone();
    tree.resize(sx, sy);
}

unsafe fn window_buffer_mode_update(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<BufferModeState>();
    let (tree, pane, editor_pid) = {
        let state = state.borrow();
        (
            state
                .tree
                .clone(),
            state.pane,
            state
                .editor
                .as_deref()
                .map(|editor| spawn_get_editor_pid(Some(editor))),
        )
    };
    tree.rebuild();
    tree.draw();
    window_buffer_draw_waiting(pane, editor_pid);
    (*pane.resolve())
        .flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
}

unsafe fn window_buffer_do_delete(
    core: &CoreState,
    tree: &ModeTree,
    item: &Rc<BufferModeItem>,
    _c: *mut Client,
    _key: Key,
) {
    if Rc::ptr_eq(
        item,
        &tree
            .current_item()
            .buffer(),
    ) && !tree.down(false)
    {
        tree.up(false);
    }
    if let Some(buffer) = paste_get(core, &item.name) {
        paste_free_bytes(core, buffer.name(), buffer.order());
    }
}
unsafe fn window_buffer_do_paste(
    core: &CoreState,
    command: &[u8],
    item: &BufferModeItem,
    client: *mut Client,
    _key: Key,
) {
    if paste_get(core, &item.name).is_some() {
        ModeTree::run_command(client, None, command, &item.name);
    }
}
unsafe fn window_buffer_draw_waiting(pane: ModePane, editor_pid: Option<i32>) {
    let mut ctx;
    let pane = &*pane.resolve();
    let mut s: *mut Screen = pane.screen();
    let mut gc: Cell = Cell::default();
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut box_w: u32 = 0;
    let mut box_h: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut text_x: u32 = 0;
    let Some(pid) = editor_pid else {
        return;
    };
    let screen = &*s;
    let grid = screen.grid();
    sx = grid.width;
    sy = grid.height;
    if sx == 0 as u32 || sy == 0 as u32 {
        return;
    }
    let waiting;
    let text: &[u8] = if pid == -1 {
        b"WAITING FOR EDITOR"
    } else {
        waiting = format!("WAITING FOR EDITOR (PID {pid})");
        waiting.as_bytes()
    };
    let textlen = text.len();
    box_w = (textlen + 4) as u32;
    box_h = 3;
    // A pane smaller than the waiting box draws nothing. C's centered subtraction is then in range.
    if sx < box_w || sy < box_h {
        return;
    }
    x = (sx - box_w) / 2;
    y = (sy - box_h) / 2;
    text_x = x + ((box_w as usize - textlen) / 2) as u32;
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    ctx = ScreenWriter::start(&mut *s);
    screen_write_cursormove(&mut ctx, Some(x), Some(y), false);
    screen_write_box(&mut ctx, box_w, box_h, BoxLines::BOX_LINES_DEFAULT, &raw mut gc, ptr::null());
    screen_write_cursormove(&mut ctx, Some(x + 1), Some(y + 1), false);
    screen_write_clearcharacter(&mut ctx, box_w - 2, gc.background);
    screen_write_cursormove(&mut ctx, Some(text_x), Some(y + 1), false);
    screen_write_nputs(&mut ctx, (box_w - 2) as isize, &raw mut gc, |out| out.bytes(text));
    ctx.finish();
}
unsafe fn window_buffer_edit_close_cb(
    mut buf: *mut ::core::ffi::c_char,
    mut len: usize,
    edit: Box<BufferEditState>,
) {
    let core = edit
        .core
        .state();
    let mode = edit
        .mode
        .upgrade()
        .filter(|state| {
            state
                .borrow()
                .tree
                .is_live()
        });
    if let Some(state) = &mode {
        state
            .borrow_mut()
            .editor = None;
    }
    if buf.is_null() || len == 0 as usize {
        return;
    }
    let Some(buffer) = paste_get(core, &edit.name) else {
        return;
    };
    if buffer.order() != edit.order {
        return;
    }
    let old_data = buffer.data();
    if !old_data.is_empty()
        && old_data[old_data.len() - 1] != b'\n'
        && i32::from(*buf.offset((len - 1) as isize)) == i32::from(b'\n')
    {
        len -= 1;
    }
    if len != 0 as usize {
        let replacement = std::slice::from_raw_parts(buf.cast(), len).to_vec();
        free(buf.cast());
        paste_replace_bytes(core, &edit.name, edit.order, replacement);
    }
    if let Some(state) = mode {
        let (tree, pane, editor_pid) = {
            let state = state.borrow();
            (
                state
                    .tree
                    .clone(),
                state.pane,
                state
                    .editor
                    .as_deref()
                    .map(|editor| spawn_get_editor_pid(Some(editor))),
            )
        };
        tree.rebuild();
        tree.draw();
        window_buffer_draw_waiting(pane, editor_pid);
        (*pane.resolve())
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    }
}
unsafe fn window_buffer_start_edit(context: &mut ModeCtx<'_>, item: &BufferModeItem, client: *mut Client) {
    let state = context.state::<BufferModeState>();
    if state
        .borrow()
        .editor
        .is_some()
    {
        return;
    }
    let Some(buffer) = paste_get(context.core(), &item.name) else {
        return;
    };
    let mode = state
        .borrow()
        .weak
        .clone();
    let edit = Box::new(BufferEditState {
        core: context
            .core()
            .handle(),
        mode,
        name: BString::from(buffer.name()),
        order: buffer.order(),
    });
    let editor = spawn_editor(
        client,
        buffer.data(),
        Box::new(move |buffer, length| unsafe { window_buffer_edit_close_cb(buffer, length, edit) }),
    );
    state
        .borrow_mut()
        .editor = editor;
}
unsafe fn window_buffer_mode_key(context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    let core = context.core();
    let client = context.client_pointer(arguments.client);
    let mut key = arguments.key;
    let pane = context.pane();
    let state = context.state::<BufferModeState>();
    let (tree, editor_active, command) = {
        let state = state.borrow();
        (
            state
                .tree
                .clone(),
            state
                .editor
                .is_some(),
            state
                .command
                .clone(),
        )
    };
    let mut finished = false;
    if paste_is_empty(core) {
        finished = true;
    } else if editor_active {
        if key == Key::from_char('q') || key == Key::from_char('\u{1b}') || key == Key::from_char('\u{3}') {
            finished = true;
        }
    } else {
        finished = tree.key(client, &mut key, arguments.mouse, None, None);
        match u64::from(key) {
            101 => {
                let item = tree
                    .current_item()
                    .buffer();
                window_buffer_start_edit(context, &item, client);
            }
            100 => {
                let item = tree
                    .current_item()
                    .buffer();
                window_buffer_do_delete(core, &tree, &item, client, key);
                tree.rebuild();
            }
            68 => {
                tree.each_tagged(
                    |item, client, key| window_buffer_do_delete(core, &tree, &item.buffer(), client, key),
                    client,
                    key,
                    false,
                );
                tree.rebuild();
            }
            80 => {
                tree.each_tagged(
                    |item, client, key| window_buffer_do_paste(core, &command, &item.buffer(), client, key),
                    client,
                    key,
                    false,
                );
                finished = true;
            }
            112 | 13 => {
                let item = tree
                    .current_item()
                    .buffer();
                window_buffer_do_paste(core, &command, &item, client, key);
                finished = true;
            }
            _ => {}
        }
    }
    if finished || paste_is_empty(core) {
        window_pane_reset_mode(pane);
    } else {
        tree.draw();
        let (pane, editor_pid) = {
            let state = state.borrow();
            (
                state.pane,
                state
                    .editor
                    .as_deref()
                    .map(|editor| spawn_get_editor_pid(Some(editor))),
            )
        };
        window_buffer_draw_waiting(pane, editor_pid);
        (*pane.resolve())
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
    };
}

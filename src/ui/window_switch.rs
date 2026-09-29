use crate::app::core::CoreHandle;
pub use crate::app::server_client::Client;
use crate::app::server_fn::{server_redraw_window, server_unzoom_window};
use crate::command::cmd::{cmd_mouse_at, cmd_template_replace};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_from_session, cmd_find_from_winlink};
use crate::command::cmd_parse::cmd_parse_and_append;
use crate::command::cmd_queue::{QueueState, QueueStateFlags};
pub use crate::format::FormatTree;
use crate::format::draw::format_draw;
use crate::format::fuzzy::fuzzy_match;
use crate::mux::SessionId;
pub use crate::mux::session::Session;
use crate::mux::session::session_find_by_id;

use crate::mux::window::{
    ModeCtx, ModeId, ModeInitArgs, ModeKeyArgs, ModeStateScreen, WindowModeDescriptor, window_pane_reset_mode,
    window_zoom, winlink_find_by_index,
};
pub use crate::mux::window::{Pane, WinLink};
use crate::terminal::colour::{AnsiColour, Colour};
use crate::terminal::grid::{Cell, grid_default_cell};
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen::{CursorStyle, Screen};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_cell, screen_write_clearendofline, screen_write_clearscreen, screen_write_cursormove,
};
use crate::terminal::style::style_apply;
use crate::ui::mode_tree::ModePane;
pub use crate::ui::prompt::Prompt;
use crate::ui::prompt::PromptCallbacks;
pub use crate::ui::prompt::{PromptCreateOptions, PromptDrawContext, PromptKeyResult, PromptKind, PromptResult};
use crate::ui::prompt::{
    prompt_create, prompt_draw, prompt_incremental_start, prompt_key, prompt_mouse, prompt_set_options,
    prompt_update,
};
pub use crate::ui::sort::{SortCriteria, SortOrder};
use crate::ui::sort::{sort_get_sessions, sort_get_winlinks};
use crate::ui::status::status_message_set;
use bstr::BString;
use std::{ffi::CStr, ptr, rc::Rc};

use crate::platform::bytes::build_c_string_or_fatal;

pub use crate::config::key_string::Key;
use crate::platform::libc_bindings::{free, toupper};
#[derive(Default)]
pub struct SwitchModeState {
    pub(crate) pane: ModePane,
    pub screen: Screen,
    pub zoomed: i32,
    pub format: BString,
    pub command: BString,
    pub r#type: SwitchItemKind,
    pub filter: BString,
    pub prompt: *mut Prompt,
    pub prompt_cx: u32,
    pub item_list: Vec<SwitchItem>,
    pub matches: Vec<usize>,
    pub current: u32,
    pub offset: u32,
}

impl SwitchModeState {
    fn pane(&self) -> *mut Pane {
        self.pane
            .resolve()
    }

    fn set_pane(&mut self, pane: &Pane) {
        self.pane
            .set(pane);
    }

    fn visible_rows(&self) -> u32 {
        let height = self
            .screen
            .grid()
            .height;
        if height <= 1 {
            return 0;
        }
        height - 1
    }

    fn set_current(&mut self, mut current: u32) {
        let visible = self.visible_rows();
        if self
            .matches
            .is_empty()
        {
            self.current = 0;
            self.offset = 0;
            return;
        }
        let last = self
            .matches
            .len() as u32
            - 1;
        if current > last {
            current = last;
        }
        self.current = current;
        if self.current < self.offset {
            self.offset = self.current;
        } else if visible != 0 && self.current >= self.offset + visible {
            self.offset = self.current - visible + 1;
        }
    }
}

impl ModeStateScreen for SwitchModeState {
    fn mode_screen(&mut self) -> ptr::NonNull<Screen> {
        ptr::NonNull::from(&mut self.screen)
    }
}

#[derive(Default)]
pub struct SwitchItem {
    pub r#type: SwitchItemKind,
    pub session: i32,
    pub winlink: i32,
    pub tag: u64,
    pub text: BString,
    pub r#match: Option<BString>,
    pub score: u32,
    pub order: u32,
}
impl SwitchItem {
    unsafe fn for_session(model: CoreHandle, format: &[u8], session_pointer: *mut Session, order: u32) -> Self {
        let session = &*session_pointer;
        let mut format_tree = FormatTree::new(model, ptr::null_mut(), None, FORMAT_NONE, 0);
        format_tree.defaults(ptr::null_mut(), session_pointer, ptr::null_mut(), ptr::null_mut());
        Self {
            r#type: SwitchItemKind::WINDOW_SWITCH_TYPE_SESSION,
            session: session
                .id
                .get() as i32,
            winlink: -1,
            tag: session_pointer.expose_provenance() as u64,
            text: format_tree.expand(format),
            order,
            ..Self::default()
        }
    }

    unsafe fn for_window(model: CoreHandle, format: &[u8], winlink_pointer: *mut WinLink, order: u32) -> Self {
        let winlink = &*winlink_pointer;
        let session_pointer = winlink.session();
        let session = &*session_pointer;
        let mut format_tree = FormatTree::new(model, ptr::null_mut(), None, FORMAT_NONE, 0);
        format_tree.defaults(ptr::null_mut(), session_pointer, winlink_pointer, ptr::null_mut());
        Self {
            r#type: SwitchItemKind::WINDOW_SWITCH_TYPE_WINDOW,
            session: session
                .id
                .get() as i32,
            winlink: winlink.idx,
            tag: winlink_pointer.expose_provenance() as u64,
            text: format_tree.expand(format),
            order,
            ..Self::default()
        }
    }

    fn compare_rank(&self, other: &Self) -> std::cmp::Ordering {
        other
            .score
            .cmp(&self.score)
            .then_with(|| {
                self.order
                    .cmp(&other.order)
            })
    }
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct SwitchItemKind(pub u32);
impl SwitchItemKind {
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
pub const WINDOW_SWITCH_DEFAULT_COMMAND: &CStr = c"switch-client -Zt '%%'";
pub const WINDOW_SWITCH_DEFAULT_FORMAT: &CStr =
    c"#{?window_format,#{window_name} #[dim]#{session_name}:#{window_index}#{window_flags}#[default] #[dim]#{pane_current_command}#[default] #[dim]#{?#{!=:#{pane_title},#{host_short}},#{pane_title},}#[default],#{session_name} #[dim]#{session_windows} windows#[default] #{?session_attached,attached,#[dim]detached#[default]} #[dim]#{window_name}#[default]}";
pub static window_switch_mode: WindowModeDescriptor = {
    let mut descriptor = WindowModeDescriptor::native(
        c"switch-mode",
        Some(WINDOW_SWITCH_DEFAULT_FORMAT),
        0,
        window_switch_init,
        window_switch_mode_teardown,
    );
    descriptor.resize = Some(window_switch_mode_resize);
    descriptor.key = Some(window_switch_mode_key);
    descriptor
};
unsafe fn window_switch_build(context: &mut ModeCtx<'_>) {
    let state = context.state::<SwitchModeState>();
    let (model, item_kind, filter, format, width) = {
        let data = state.borrow();
        let pane_pointer = data.pane();
        let pane = &*pane_pointer;
        (
            pane.model(),
            data.r#type,
            data.filter
                .clone(),
            data.format
                .clone(),
            data.screen
                .grid()
                .width,
        )
    };
    let mut sort_crit: SortCriteria = SortCriteria {
        order: SortOrder::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    sort_crit.order = SortOrder::SORT_NAME;
    sort_crit.reversed = 0;
    let mut items = Vec::new();
    match item_kind {
        SwitchItemKind::WINDOW_SWITCH_TYPE_SESSION => {
            for (order, session) in sort_get_sessions(&raw mut sort_crit)
                .into_iter()
                .enumerate()
            {
                items.push(SwitchItem::for_session(model, &format, session, order as u32));
            }
        }
        SwitchItemKind::WINDOW_SWITCH_TYPE_WINDOW => {
            for (order, winlink) in sort_get_winlinks(&raw mut sort_crit)
                .into_iter()
                .enumerate()
            {
                items.push(SwitchItem::for_window(model, &format, winlink, order as u32));
            }
        }
        _ => {}
    }

    let core = context.core();
    let mut matches = Vec::new();
    for (index, item) in items
        .iter_mut()
        .enumerate()
    {
        if filter.is_empty() {
            matches.push(index);
            continue;
        }
        item.r#match = core.with_style_hyperlinks(|links| {
            fuzzy_match(links, &filter, &item.text, width, Some(&mut item.score))
        });
        if item
            .r#match
            .is_some()
        {
            matches.push(index);
        }
    }
    matches.sort_by(|left, right| items[*left].compare_rank(&items[*right]));

    let state = context.state::<SwitchModeState>();
    let mut data = state.borrow_mut();
    data.item_list = items;
    data.matches = matches;
}
unsafe fn window_switch_draw_screen(context: &mut ModeCtx<'_>) {
    let pane_pointer = context.pane();
    let pane = &*pane_pointer;
    let options = pane
        .model()
        .state()
        .options(crate::config::options::OptionOwner::Pane(pane.model_key()));
    let mut mgc: Cell = Cell::default();
    let mut sgc: Cell = Cell::default();
    style_apply(
        &mut mgc,
        options,
        b"switch-mode-match-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    style_apply(&mut sgc, options, b"mode-style\0".as_ptr() as *const ::core::ffi::c_char, ptr::null_mut());

    let state = context.state::<SwitchModeState>();
    let (rows, prompt, width, height) = {
        let data = state.borrow();
        let rows = data
            .matches
            .iter()
            .skip(data.offset as usize)
            .take(data.visible_rows() as usize)
            .enumerate()
            .map(|(row, &item_index)| {
                let item = &data.item_list[item_index];
                (
                    row as u32,
                    item.text
                        .clone(),
                    item.r#match
                        .clone(),
                    data.offset + row as u32 == data.current,
                )
            })
            .collect::<Vec<_>>();
        let grid = data
            .screen
            .grid();
        (rows, data.prompt, grid.width, grid.height)
    };
    let mut data = state.borrow_mut();
    let SwitchModeState {
        screen,
        prompt_cx,
        ..
    } = &mut *data;
    let mut ctx = ScreenWriter::start(screen);
    screen_write_clearscreen(&mut ctx, Colour::Default);
    if height <= 1 {
        ctx.finish();
        return;
    }
    for (row, text, matches, selected) in rows {
        screen_write_cursormove(&mut ctx, Some(0), Some(row), false);
        if !selected {
            format_draw(&mut ctx, &grid_default_cell, width, &text, None, false);
        } else {
            screen_write_clearendofline(&mut ctx, sgc.background);
            format_draw(&mut ctx, &sgc, width, &text, None, false);
        }
        if let Some(matches) = matches {
            for column in 0..width {
                if matches[(column >> 3) as usize] & 1 << (column & 0x7) != 0 {
                    let mut gc = ctx
                        .screen
                        .grid()
                        .cell(column, row);
                    gc.attributes = mgc.attributes;
                    gc.foreground = mgc.foreground;
                    gc.background = mgc.background;
                    screen_write_cursormove(&mut ctx, Some(column), Some(row), false);
                    screen_write_cell(&mut ctx, &raw mut gc);
                }
            }
        }
    }
    if !prompt.is_null() {
        let mut draw_context = PromptDrawContext {
            cursor_x: ptr::from_mut(prompt_cx),
            area_x: 0,
            area_width: width,
            prompt_line: height - 1,
        };
        ctx.screen
            .mode
            .insert(ScreenMode::CURSOR);
        prompt_draw(prompt, &mut ctx, &raw mut draw_context);
        screen_write_cursormove(&mut ctx, Some(*prompt_cx), Some(height - 1), false);
    }
    ctx.finish();
}
unsafe fn window_switch_init(context: &mut ModeCtx<'_>, mut init: ModeInitArgs<'_>) -> bool {
    let mode_id = context.id();
    let pane_pointer = context.pane();
    let pane = &*pane_pointer;
    let (core, _) = context.deadline_owner();
    let arguments = init
        .arguments
        .as_deref();
    let mut data = SwitchModeState::default();
    data.set_pane(pane);
    data.r#type = if arguments.is_some_and(|arguments| arguments.flag_count(b'w') != 0) {
        SwitchItemKind::WINDOW_SWITCH_TYPE_WINDOW
    } else {
        SwitchItemKind::WINDOW_SWITCH_TYPE_SESSION
    };
    data.format = match arguments {
        Some(arguments) if arguments.flag_count(b'F') != 0 => BString::from(
            arguments
                .get(b'F')
                .expect("switch format flag has a value"),
        ),
        _ => BString::from(WINDOW_SWITCH_DEFAULT_FORMAT.to_bytes()),
    };
    data.command = match arguments {
        Some(arguments) if arguments.count() != 0 => BString::from(
            arguments
                .string(0)
                .expect("switch command argument is present"),
        ),
        _ => BString::from(WINDOW_SWITCH_DEFAULT_COMMAND.to_bytes()),
    };
    let mut pd: PromptCreateOptions = PromptCreateOptions {
        core: pane.model(),
        fs: ptr::null(),
        prompt: ptr::null(),
        input: ptr::null(),
        r#type: PromptKind::PROMPT_TYPE_COMMAND,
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
    let target = init
        .target
        .expect("switch mode requires a command target");
    let fs = ptr::from_ref(target);
    prompt_set_options(&raw mut pd, target.session());
    pd.fs = fs;
    pd.prompt = b"(search) \0".as_ptr() as *const ::core::ffi::c_char;
    pd.input = b"\0".as_ptr() as *const ::core::ffi::c_char;
    pd.r#type = PromptKind::PROMPT_TYPE_SEARCH;
    pd.flags = PROMPT_INCREMENTAL | PROMPT_NOFORMAT | PROMPT_ISMODE | PROMPT_EDITARROWS;
    pd.callbacks = Some(PromptCallbacks {
        input: Some(Box::new(move |input, key| window_switch_prompt_callback(core, mode_id, input, key))),
        on_free: None,
    });
    data.prompt = prompt_create(&mut pd);
    let filter = build_c_string_or_fatal(|value| value.bytes(&data.filter));
    let screen = &mut data.screen;
    let base_screen = &pane.base;
    let base_grid = base_screen.grid();
    screen.init(base_grid.width, base_grid.height, 0 as u32);
    let should_zoom = if arguments.is_none_or(|arguments| arguments.flag_count(b'Z') == 0) {
        data.zoomed = -1;
        false
    } else {
        let window_pointer = pane.window();
        let window = &*window_pointer;
        data.zoomed = window.flags & WINDOW_ZOOMED;
        data.zoomed == 0
    };
    let prompt = data.prompt;
    context.install_state(data, false);
    prompt_update(prompt, b"(search) \0".as_ptr() as *const ::core::ffi::c_char, filter.as_ptr());
    if should_zoom {
        let pane_pointer = context.pane();
        if window_zoom(pane_pointer) == 0 {
            let pane = &*context.pane();
            server_redraw_window(pane.window());
        }
    }
    window_switch_build(context);
    prompt_incremental_start(prompt);
    window_switch_draw_screen(context);
    true
}
unsafe fn window_switch_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    context
        .state::<SwitchModeState>()
        .borrow_mut()
        .screen
        .resize(sx, sy, false);
    window_switch_build(context);

    let state = context.state::<SwitchModeState>();
    let current = state
        .borrow()
        .current;
    state
        .borrow_mut()
        .set_current(current);
    window_switch_draw_screen(context);
}

unsafe fn window_switch_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<SwitchModeState>();
    let (zoomed, pane_pointer) = {
        let data = state.borrow();
        (data.zoomed, data.pane())
    };
    if zoomed == 0 {
        server_unzoom_window((*pane_pointer).window());
    }

    let state = context.state::<SwitchModeState>();
    let mut data = state.borrow_mut();
    data.item_list
        .clear();
    data.matches
        .clear();
    if !data
        .prompt
        .is_null()
    {
        let prompt = std::mem::replace(&mut data.prompt, ptr::null_mut());
        drop(Box::from_raw(prompt));
    }
    data.screen
        .free();
}
unsafe fn window_switch_run_command(context: &mut ModeCtx<'_>, client: *mut Client) -> i32 {
    let state = context.state::<SwitchModeState>();
    let (item_kind, session_id, winlink_index, command_template) = {
        let data = state.borrow();
        let Some(&item_index) = data
            .matches
            .get(data.current as usize)
        else {
            return 0;
        };
        let item = &data.item_list[item_index];
        (
            item.r#type,
            item.session,
            item.winlink,
            data.command
                .clone(),
        )
    };
    let mut state_target = FindState::default();
    let mut target = None;
    cmd_find_clear_state(&mut state_target, FindFlags::empty());
    match item_kind {
        SwitchItemKind::WINDOW_SWITCH_TYPE_SESSION => {
            let session_pointer = session_find_by_id(context.core(), SessionId::new(session_id as u32));
            if !session_pointer.is_null() {
                let session = &*session_pointer;
                target = Some(build_c_string_or_fatal(|value| {
                    value.bytes(b"=");
                    value.bytes(&session.name);
                    value.bytes(b":");
                }));
                cmd_find_from_session(&mut state_target, session_pointer, FindFlags::empty());
            }
        }
        SwitchItemKind::WINDOW_SWITCH_TYPE_WINDOW => {
            let session_pointer = session_find_by_id(context.core(), SessionId::new(session_id as u32));
            if !session_pointer.is_null() {
                let winlink_pointer = winlink_find_by_index(&raw mut (*session_pointer).windows, winlink_index);
                if !winlink_pointer.is_null() {
                    let session = &*session_pointer;
                    let index = (*winlink_pointer).idx;
                    target = Some(build_c_string_or_fatal(|value| {
                        value.bytes(b"=");
                        value.bytes(&session.name);
                        write!(value, ":{index}.");
                    }));
                    cmd_find_from_winlink(&mut state_target, winlink_pointer, FindFlags::empty());
                }
            }
        }
        _ => {}
    }
    let Some(target) = target else {
        return 0;
    };
    let template = build_c_string_or_fatal(|value| value.bytes(&command_template));
    let command = cmd_template_replace(template.as_ptr(), target.as_ptr(), 1);
    if !command.is_null() && *command as i32 != '\0' as i32 {
        let state = Rc::new(QueueState::new(Some(&state_target), None, QueueStateFlags::empty()));
        if let Err(error) = cmd_parse_and_append(command, ptr::null_mut(), client, Some(state))
            && !client.is_null()
        {
            let mut error = std::ffi::CString::from(error).into_bytes();
            if let Some(first) = error.first_mut() {
                *first = toupper(*first as i32) as u8;
            }
            status_message_set(client, -1, 1, 0, 0, |message| message.bytes(&error));
        }
    }
    free(command as *mut ::core::ffi::c_void);
    1
}
unsafe fn window_switch_prompt_callback(
    core: CoreHandle,
    mode_id: ModeId,
    input: *const ::core::ffi::c_char,
    result: PromptKeyResult,
) -> PromptResult {
    if result.0 != PromptKeyResult::PROMPT_KEY_HANDLED.0 {
        return PromptResult::PROMPT_CONTINUE;
    }
    let mut filter = BString::default();
    if !input.is_null() && *input != 0 {
        let mut cursor = input.add(1);
        while *cursor != 0 {
            filter.push(*cursor as u8);
            cursor = cursor.add(1);
        }
    }
    core.state()
        .with_mode(mode_id, |context| {
            context
                .state::<SwitchModeState>()
                .borrow_mut()
                .filter = filter;
            window_switch_build(context);
            let state = context.state::<SwitchModeState>();
            let mut data = state.borrow_mut();
            data.current = 0;
            data.offset = 0;
        });
    PromptResult::PROMPT_CONTINUE
}
unsafe fn window_switch_mode_key(context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    let client = context.client_pointer(arguments.client);
    let mut key = arguments.key;
    let mouse = match arguments.mouse {
        Some(mouse) => ptr::from_mut(mouse),
        None => ptr::null_mut(),
    };
    let state = context.state::<SwitchModeState>();
    let (mut current, mut size, prompt, screen_width, screen_height, offset, visible) = {
        let data = state.borrow();
        let grid = data
            .screen
            .grid();
        (
            data.current,
            data.matches
                .len() as u32,
            data.prompt,
            grid.width,
            grid.height,
            data.offset,
            data.visible_rows(),
        )
    };
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut redraw = 0;
    if key.is_mouse() {
        let pane_pointer = context.pane();
        if mouse.is_null() || cmd_mouse_at(pane_pointer, mouse, &raw mut x, &raw mut y, 0) != 0 {
            return;
        }
        if !prompt.is_null()
            && screen_height != 0
            && y == screen_height - 1
            && (*mouse).button & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_1 as u32
            && (*mouse).button & MOUSE_MASK_DRAG as u32 == 0
            && !((*mouse).button & MOUSE_MASK_BUTTONS as u32 == 3 as u32)
        {
            let result = prompt_mouse(prompt, x, 0, screen_width, &raw mut redraw);
            if redraw != 0 || result.0 == PromptKeyResult::PROMPT_KEY_HANDLED.0 {
                window_switch_draw_screen(context);
                let pane = &mut *context.pane();
                pane.flags
                    .insert(crate::mux::window::PaneFlags::REDRAW);
            }
            return;
        }
        match u64::from(key) {
            38654705664 => {
                if size != 0 && current != 0 {
                    state
                        .borrow_mut()
                        .set_current(current - 1);
                }
            }
            34359738368 => {
                if size != 0 && current != size - 1 {
                    state
                        .borrow_mut()
                        .set_current(current + 1);
                }
            }
            17179869440 | 47244640512 => {
                if y >= visible || offset + y >= size {
                    return;
                }
                state
                    .borrow_mut()
                    .set_current(offset + y);
                if key == Key::DOUBLECLICK1_PANE {
                    if window_switch_run_command(context, client) != 0 {
                        window_pane_reset_mode(context.pane());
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
                if window_switch_run_command(context, client) != 0 {
                    window_pane_reset_mode(context.pane());
                }
                return;
            }
            27 | 35184372088923 | 35184372088931 | 35184372088935 => {
                window_pane_reset_mode(context.pane());
                return;
            }
            _ => {}
        }
        if !prompt.is_null() {
            let result = prompt_key(prompt, key, &raw mut redraw);
            if redraw != 0 {
                window_switch_draw_screen(context);
                let pane = &mut *context.pane();
                pane.flags
                    .insert(crate::mux::window::PaneFlags::REDRAW);
            }
            if result.0 == PromptKeyResult::PROMPT_KEY_HANDLED.0
                || result.0 == PromptKeyResult::PROMPT_KEY_NOT_HANDLED.0
            {
                return;
            }
            let state = context.state::<SwitchModeState>();
            let data = state.borrow();
            current = data.current;
            size = data
                .matches
                .len() as u32;
        }
        match u64::from(key) {
            8589934619 => {
                if size != 0 {
                    if current == 0 {
                        context
                            .state::<SwitchModeState>()
                            .borrow_mut()
                            .set_current(size - 1);
                    } else {
                        context
                            .state::<SwitchModeState>()
                            .borrow_mut()
                            .set_current(current - 1);
                    }
                }
            }
            8589934620 => {
                if size != 0 {
                    if current == size - 1 {
                        context
                            .state::<SwitchModeState>()
                            .borrow_mut()
                            .set_current(0);
                    } else {
                        context
                            .state::<SwitchModeState>()
                            .borrow_mut()
                            .set_current(current + 1);
                    }
                }
            }
            8589934617 => {
                let visible = context
                    .state::<SwitchModeState>()
                    .borrow()
                    .visible_rows();
                if current >= visible {
                    context
                        .state::<SwitchModeState>()
                        .borrow_mut()
                        .set_current(current - visible);
                } else {
                    context
                        .state::<SwitchModeState>()
                        .borrow_mut()
                        .set_current(0);
                }
            }
            8589934616 => {
                let visible = context
                    .state::<SwitchModeState>()
                    .borrow()
                    .visible_rows();
                context
                    .state::<SwitchModeState>()
                    .borrow_mut()
                    .set_current(current + visible);
            }
            8589934614 => {
                context
                    .state::<SwitchModeState>()
                    .borrow_mut()
                    .set_current(0);
            }
            8589934615 => {
                if size > 0 {
                    context
                        .state::<SwitchModeState>()
                        .borrow_mut()
                        .set_current(size - 1);
                }
            }
            _ => {}
        }
    }
    window_switch_draw_screen(context);
    let pane = &mut *context.pane();
    pane.flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
}

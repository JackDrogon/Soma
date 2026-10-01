use crate::app::core::CoreState;
use crate::command::cmd::template_replace;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_parse::cmd_parse_and_append;
use crate::command::cmd_queue::{QueueState, QueueStateFlags};
pub use crate::format::FormatTree;
use crate::format::draw::format_draw;
use crate::format::fuzzy::fuzzy_match;
use crate::mux::model::{ClientKey, SessionKey, WinLinkKey};

use crate::mux::window::{
    ModeCtx, ModeId, ModeInitArgs, ModeKeyArgs, ModeStateScreen, WindowModeDescriptor, window_pane_reset_mode,
    window_zoom,
};
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, grid_default_cell};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::style::style_apply;
pub use crate::ui::prompt::Prompt;
use crate::ui::prompt::{PromptCallbacks, PromptOptions};
pub use crate::ui::prompt::{PromptDrawContext, PromptKeyResult, PromptKind, PromptResult};
use crate::ui::prompt::{PromptInput, prompt_create, prompt_update};
pub use crate::ui::sort::{SortCriteria, SortOrder};
use crate::ui::sort::{sort_get_sessions, sort_get_winlinks};
use crate::ui::status::status_message_set;
use bstr::BString;
use std::{ffi::CStr, rc::Rc};

use crate::platform::bytes::build_c_string_or_fatal;

pub use crate::config::key_string::Key;
#[derive(Default)]
pub struct SwitchModeState {
    pub screen: Screen,
    pub zoomed: Option<bool>,
    pub format: BString,
    pub command: BString,
    pub r#type: SwitchItemKind,
    pub filter: BString,
    prompt: Option<Box<Prompt>>,
    pub prompt_cx: u32,
    pub item_list: Vec<SwitchItem>,
    pub matches: Vec<usize>,
    pub current: u32,
    pub offset: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    mod selection {
        use super::*;

        /// Given more matches than screen rows, when selecting outside the viewport, then the prompt row is reserved.
        #[test]
        fn selection_scrolls_without_using_the_prompt_row() {
            // Given
            let options = crate::terminal::screen_write::test_support::ScreenOptions::install();
            let mut state = SwitchModeState::default();
            state
                .screen
                .init(options.core(), 20, 4, 0);
            state.matches = (0..8).collect();
            // When
            state.set_current(6);
            // Then
            assert_eq!((state.current, state.offset, state.visible_rows()), (6, 4, 3));
            // When
            state.set_current(1);
            // Then
            assert_eq!((state.current, state.offset), (1, 1));
            state
                .matches
                .clear();
            state.set_current(7);
            assert_eq!((state.current, state.offset), (0, 0));
        }
    }

    #[test]
    fn fuzzy_rank_prefers_larger_scores_then_original_order() {
        let mut items = [
            SwitchItem {
                score: 4,
                order: 0,
                ..SwitchItem::default()
            },
            SwitchItem {
                score: 9,
                order: 2,
                ..SwitchItem::default()
            },
            SwitchItem {
                score: 9,
                order: 1,
                ..SwitchItem::default()
            },
        ];
        items.sort_by(SwitchItem::compare_rank);
        let order: Vec<_> = items
            .iter()
            .map(|item| item.order)
            .collect();
        assert_eq!(order, [1, 2, 0]);
    }

    #[test]
    fn unfiltered_rank_preserves_the_sorted_build_order() {
        let mut items = [
            SwitchItem {
                order: 2,
                ..SwitchItem::default()
            },
            SwitchItem {
                order: 0,
                ..SwitchItem::default()
            },
            SwitchItem {
                order: 1,
                ..SwitchItem::default()
            },
        ];
        items.sort_by(SwitchItem::compare_rank);
        let order: Vec<_> = items
            .iter()
            .map(|item| item.order)
            .collect();
        assert_eq!(order, [0, 1, 2]);
    }
}

impl SwitchModeState {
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
    fn lend_screen(&self, read: &mut dyn FnMut(&Screen)) {
        read(&self.screen);
    }

    fn lend_screen_mut(&mut self, write: &mut dyn FnMut(&mut Screen)) {
        write(&mut self.screen);
    }
}

#[derive(Clone, Debug, Default)]
pub struct SwitchItem {
    pub r#type: SwitchItemKind,
    pub(crate) session: Option<SessionKey>,
    pub winlink: Option<i32>,
    pub text: BString,
    pub r#match: Option<BString>,
    pub score: u32,
    pub order: usize,
}
impl SwitchItem {
    fn for_session(core: &CoreState, format: &[u8], key: SessionKey, order: usize) -> Option<Self> {
        core.with_registry(|registry| {
            registry
                .session(key)
                .map(|_| ())
        })?;
        let mut format_tree =
            FormatTree::new_for_keys(core, crate::format::FormatContext::Jobs, None, None, FORMAT_NONE, 0);
        format_tree.defaults_by_key(None, Some(key), None, None);
        Some(Self {
            r#type: SwitchItemKind::Session,
            session: Some(key),
            winlink: None,
            text: format_tree.expand(format),
            order,
            ..Self::default()
        })
    }

    fn for_window(core: &CoreState, format: &[u8], key: WinLinkKey, order: usize) -> Option<Self> {
        let (session, index) = core.with_registry(|registry| {
            let link = registry.winlink(key)?;
            registry.session(link.session)?;
            Some((link.session, link.idx))
        })?;
        let mut format_tree =
            FormatTree::new_for_keys(core, crate::format::FormatContext::Jobs, None, None, FORMAT_NONE, 0);
        format_tree.defaults_by_key(None, Some(session), Some(key), None);
        Some(Self {
            r#type: SwitchItemKind::Window,
            session: Some(session),
            winlink: Some(index),
            text: format_tree.expand(format),
            order,
            ..Self::default()
        })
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwitchItemKind {
    #[default]
    Session,
    Window,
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
fn window_switch_build(context: &mut ModeCtx<'_>) {
    let state = context.state::<SwitchModeState>();
    let (item_kind, filter, format, width) = {
        let data = state.borrow();
        (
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
    let sort_criteria = SortCriteria {
        order: SortOrder::SORT_NAME,
        reversed: 0,
        order_seq: &[],
    };
    let core = context.core();
    let mut items = Vec::new();
    match item_kind {
        SwitchItemKind::Session => {
            let keys = sort_get_sessions(core, &sort_criteria);
            for (order, session) in keys
                .into_iter()
                .enumerate()
            {
                if let Some(item) = SwitchItem::for_session(core, &format, session, order) {
                    items.push(item);
                }
            }
        }
        SwitchItemKind::Window => {
            let keys = sort_get_winlinks(core, &sort_criteria);
            for (order, winlink) in keys
                .into_iter()
                .enumerate()
            {
                if let Some(item) = SwitchItem::for_window(core, &format, winlink, order) {
                    items.push(item);
                }
            }
        }
    }

    let mut matches = Vec::with_capacity(items.len());
    for (index, item) in items
        .iter_mut()
        .enumerate()
    {
        if filter.is_empty() {
            matches.push(index);
            continue;
        }
        item.r#match = core.with_style_hyperlinks(|links| {
            fuzzy_match(core.utf8(), links, &filter, &item.text, width, Some(&mut item.score))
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
impl SwitchModeState {
    fn draw(context: &mut ModeCtx<'_>) {
        let options = context
            .core()
            .options(crate::config::options::OptionOwner::Pane(context.pane_key()));
        let mut mgc: Cell = Cell::default();
        let mut sgc: Cell = Cell::default();
        style_apply(&mut mgc, options, b"switch-mode-match-style", None);
        style_apply(&mut sgc, options, b"mode-style", None);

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
            (
                rows,
                data.prompt
                    .as_deref()
                    .map(|prompt| {
                        prompt.drawing(
                            context
                                .core()
                                .utf8(),
                        )
                    }),
                grid.width,
                grid.height,
            )
        };
        let mut draw_context = PromptDrawContext {
            cursor_x: 0,
            area_x: 0,
            area_width: width,
            prompt_line: height.saturating_sub(1),
        };
        let prepared = if height > 1 {
            prompt
                .as_ref()
                .map(|prompt| prompt.prepare(context.core(), &draw_context))
        } else {
            None
        };
        let mut data = state.borrow_mut();
        let SwitchModeState {
            screen,
            prompt_cx,
            ..
        } = &mut *data;
        let mut ctx = ScreenWriter::start(context.core(), screen);
        ctx.clear_screen(Colour::Default);
        if height <= 1 {
            ctx.finish();
            return;
        }
        for (row, text, matches, selected) in rows {
            ctx.cursor_move(Some(0), Some(row), false);
            if !selected {
                format_draw(&mut ctx, &grid_default_cell, width, &text, None, false);
            } else {
                ctx.clear_end_of_line(sgc.background);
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
                        ctx.cursor_move(Some(column), Some(row), false);
                        ctx.write_cell(&gc);
                    }
                }
            }
        }
        if let (Some(prompt), Some(prepared)) = (prompt, prepared) {
            ctx.screen
                .mode
                .insert(ScreenMode::CURSOR);
            prompt.draw_prepared(&mut ctx, &mut draw_context, prepared);
            *prompt_cx = draw_context.cursor_x;
            ctx.cursor_move(Some(*prompt_cx), Some(height - 1), false);
        }
        ctx.finish();
    }
}
fn window_switch_init(context: &mut ModeCtx<'_>, init: ModeInitArgs<'_>) -> bool {
    let mode_id = context.id();
    let (width, height, window_key, zoomed) = context
        .core()
        .with_registry(|registry| {
            let pane = registry
                .pane(context.pane_key())
                .expect("switch pane");
            let grid = pane
                .base()
                .grid();
            let window_key = pane
                .window_key()
                .expect("switch pane window");
            let window = registry
                .window_storage(window_key)
                .expect("switch window");
            (grid.width, grid.height, window_key, window.flags & WINDOW_ZOOMED != 0)
        });
    let arguments = init
        .arguments
        .as_deref();
    let mut data = SwitchModeState::default();
    data.r#type = if arguments.is_some_and(|arguments| arguments.flag_count(b'w') != 0) {
        SwitchItemKind::Window
    } else {
        SwitchItemKind::Session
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
    let target = init
        .target
        .expect("switch mode requires a command target");
    let owner = match target.session_key() {
        Some(session) => crate::config::options::OptionOwner::Session(session),
        None => crate::config::options::OptionOwner::GlobalSession,
    };
    let options = PromptOptions {
        target: Some(*target),
        prompt: BString::from("(search) "),
        kind: PromptKind::PROMPT_TYPE_SEARCH,
        flags: PROMPT_INCREMENTAL | PROMPT_NOFORMAT | PROMPT_ISMODE | PROMPT_EDITARROWS,
        callbacks: Some(PromptCallbacks {
            input: Some(Box::new(move |core, input, key| {
                window_switch_prompt_callback(core, mode_id, input, key)
            })),
            on_free: None,
        }),
        ..PromptOptions::from_options(context.core(), owner)
    };
    data.prompt = Some(prompt_create(context.core(), options));
    let filter = build_c_string_or_fatal(|value| value.bytes(&data.filter));
    let screen = &mut data.screen;
    screen.init(context.core(), width, height, 0);
    let should_zoom = if arguments.is_none_or(|arguments| arguments.flag_count(b'Z') == 0) {
        data.zoomed = None;
        false
    } else {
        data.zoomed = Some(zoomed);
        data.zoomed == Some(false)
    };
    prompt_update(
        context.core(),
        data.prompt
            .as_deref_mut()
            .expect("switch prompt"),
        b"(search) ",
        filter.to_bytes(),
    );
    drop(context.install_state(data, false));
    if should_zoom {
        if window_zoom(context.core(), context.pane_key()) {
            crate::app::server_actions::ServerActions::new(context.core()).redraw_window(window_key);
        }
    }
    window_switch_build(context);
    let state = context.state::<SwitchModeState>();
    PromptInput::new(context.core(), |edit: &mut dyn FnMut(&mut Prompt)| {
        if let Some(prompt) = state
            .borrow_mut()
            .prompt
            .as_mut()
        {
            edit(prompt);
        }
    })
    .incremental_start();
    SwitchModeState::draw(context);
    true
}
fn window_switch_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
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
    SwitchModeState::draw(context);
}

fn window_switch_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<SwitchModeState>();
    let zoomed = {
        let data = state.borrow();
        data.zoomed
    };
    if zoomed == Some(false) {
        let window = context
            .core()
            .with_registry(|registry| {
                registry
                    .pane(context.pane_key())
                    .expect("switch pane")
                    .window_key()
            })
            .expect("switch pane window key");
        crate::app::server_actions::ServerActions::new(context.core()).unzoom_window(window);
    }

    let prompt = {
        let state = context.state::<SwitchModeState>();
        let mut data = state.borrow_mut();
        data.item_list
            .clear();
        data.matches
            .clear();
        data.screen
            .free();
        data.prompt
            .take()
    };
    drop(prompt);
}
fn window_switch_run_command(context: &mut ModeCtx<'_>, client: Option<ClientKey>) -> i32 {
    let state = context.state::<SwitchModeState>();
    let (item_kind, session_key, winlink_index, command_template) = {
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
    let selected = context
        .core()
        .with_registry(|registry| {
            let key = session_key?;
            if !registry
                .session_records()
                .is_alive(key)
            {
                return None;
            }
            let session = registry.session(key)?;
            // As in choose-tree, replacing a window at this index still selects that index.
            let link = match item_kind {
                SwitchItemKind::Session => session.current_key()?,
                SwitchItemKind::Window => session.winlink_at_index(winlink_index?)?,
            };
            let link = registry.winlink(link)?;
            let window = registry.window_storage(link.window_key()?)?;
            let mut target = FindState::default();
            target.index = -1;
            target.set_session(Some(session));
            target.set_winlink(Some(link));
            target.set_window(Some(window));
            target.set_pane(
                window
                    .active_key()
                    .and_then(|key| registry.pane(key)),
            );
            Some((
                target,
                session
                    .name
                    .clone(),
                link.idx,
            ))
        });
    let Some((state_target, name, index)) = selected else {
        return 0;
    };
    let target = build_c_string_or_fatal(|value| {
        value.bytes(b"=");
        value.bytes(&name);
        match item_kind {
            SwitchItemKind::Session => value.bytes(b":"),
            SwitchItemKind::Window => {
                write!(value, ":{index}.");
            }
        }
    });
    let command =
        template_replace(crate::platform::bytes::c_string_bytes(&command_template), target.to_bytes(), 1);
    if !command.is_empty() {
        let state =
            Rc::new(QueueState::new(context.core(), Some(&state_target), None, QueueStateFlags::empty()));
        if let Err(error) = cmd_parse_and_append(context.core(), &command, None, client, Some(state))
            && client.is_some()
        {
            let mut error = std::ffi::CString::from(error).into_bytes();
            if let Some(first) = error.first_mut() {
                *first = first.to_ascii_uppercase();
            }
            status_message_set(context.core(), client, -1, 1, 0, 0, |message| message.bytes(&error));
        }
    }
    1
}
fn window_switch_prompt_callback(
    core: &CoreState,
    mode_id: ModeId,
    input: Option<&[u8]>,
    result: PromptKeyResult,
) -> PromptResult {
    if result.0 != PromptKeyResult::PROMPT_KEY_HANDLED.0 {
        return PromptResult::PROMPT_CONTINUE;
    }
    let filter = match input {
        Some(input) if !input.is_empty() => BString::from(&input[1..]),
        _ => BString::default(),
    };
    core.modes()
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
fn window_switch_mode_key(context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    let client = arguments.client;
    let mut key = arguments.key;
    let mouse = arguments.mouse;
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
            data.prompt
                .is_some(),
            grid.width,
            grid.height,
            data.offset,
            data.visible_rows(),
        )
    };
    let mut redraw = 0;
    if key.is_mouse() {
        let Some(mouse_event) = mouse else {
            return;
        };
        let position = context
            .core()
            .with_registry(|registry| {
                registry
                    .pane(context.pane_key())
                    .expect("switch pane")
                    .mouse_position(mouse_event, false)
            });
        let Some((x, y)) = position else {
            return;
        };
        if prompt
            && screen_height != 0
            && y == screen_height - 1
            && mouse_event.button & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_1 as u32
            && mouse_event.button & MOUSE_MASK_DRAG as u32 == 0
            && mouse_event.button & MOUSE_MASK_BUTTONS as u32 != 3
        {
            let result = PromptInput::new(context.core(), |edit: &mut dyn FnMut(&mut Prompt)| {
                if let Some(prompt) = state
                    .borrow_mut()
                    .prompt
                    .as_deref_mut()
                {
                    edit(prompt);
                }
            })
            .mouse(x, 0, screen_width, &mut redraw);
            if redraw != 0 || result.0 == PromptKeyResult::PROMPT_KEY_HANDLED.0 {
                SwitchModeState::draw(context);
                context
                    .core()
                    .with_registry_mut(|registry| {
                        registry
                            .pane_mut(context.pane_key())
                            .expect("switch pane")
                            .flags
                            .insert(crate::mux::window::PaneFlags::REDRAW);
                    });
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
                        window_pane_reset_mode(context.core(), context.pane_key());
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
                    window_pane_reset_mode(context.core(), context.pane_key());
                }
                return;
            }
            27 | 35184372088923 | 35184372088931 | 35184372088935 => {
                window_pane_reset_mode(context.core(), context.pane_key());
                return;
            }
            _ => {}
        }
        if prompt {
            let result = PromptInput::new(context.core(), |edit: &mut dyn FnMut(&mut Prompt)| {
                if let Some(prompt) = state
                    .borrow_mut()
                    .prompt
                    .as_mut()
                {
                    edit(prompt);
                }
            })
            .handle_key(key, &mut redraw);
            if redraw != 0 {
                SwitchModeState::draw(context);
                context
                    .core()
                    .with_registry_mut(|registry| {
                        registry
                            .pane_mut(context.pane_key())
                            .expect("switch pane")
                            .flags
                            .insert(crate::mux::window::PaneFlags::REDRAW);
                    });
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
        let visible = state
            .borrow()
            .visible_rows();
        let next = match u64::from(key) {
            8589934619 if size != 0 => Some(if current == 0 { size - 1 } else { current - 1 }),
            8589934620 if size != 0 => Some(if current == size - 1 { 0 } else { current + 1 }),
            8589934617 => Some(current.saturating_sub(visible)),
            8589934616 => Some(current + visible),
            8589934614 => Some(0),
            8589934615 if size != 0 => Some(size - 1),
            _ => None,
        };
        if let Some(next) = next {
            state
                .borrow_mut()
                .set_current(next);
        }
    }
    SwitchModeState::draw(context);
    context
        .core()
        .with_registry_mut(|registry| {
            registry
                .pane_mut(context.pane_key())
                .expect("switch pane")
                .flags
                .insert(crate::mux::window::PaneFlags::REDRAW);
        });
}

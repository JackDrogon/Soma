use crate::app::core::CoreState;
use crate::app::server_actions::ServerActions;
pub use crate::app::server_client::KeyEvent;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_copy_state};
use crate::command::cmd_parse::cmd_parse_and_append;
use crate::command::cmd_queue::cmdq_get_error;
use crate::command::cmd_queue::{QueueItemId, QueueState, QueueStateFlags};
use crate::config::options::number as option_number;
use crate::format::FormatContext;
pub use crate::format::FormatTree;
use crate::format::draw::{format_trim_right, format_width};
use crate::geometry::{Point, Rect, Size};
use crate::mux::model::{ClientKey, WindowKey};
use crate::mux::window::window_update_focus;
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, grid_default_cell};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{draw_menu, screen_write_box};
use crate::terminal::style::Style;
use crate::terminal::tty_keys::MouseEvent;
use crate::terminal::utf8::Utf8State;
use crate::ui::screen_redraw::redraw_invalidate_scene;
use bitflags::bitflags;
use bstr::BString;
use std::rc::Rc;

pub use crate::config::key_string::Key;

pub struct MenuState {
    flags: MenuFlags,
    style: Option<BString>,
    border_style: Option<BString>,
    selected_style: Option<BString>,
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
    pub menu: Box<Menu>,
    choice: Option<usize>,
    cb: Option<Box<dyn FnOnce(Option<&CoreState>, u32, Key)>>,
}

impl MenuState {
    pub(crate) fn style_snapshot(&self) -> (FindState, [Option<BString>; 3]) {
        (
            self.fs,
            [
                self.style
                    .clone(),
                self.selected_style
                    .clone(),
                self.border_style
                    .clone(),
            ],
        )
    }

    pub(crate) fn area(&self) -> Rect {
        Rect {
            origin: Point {
                x: self.px,
                y: self.py,
            },
            size: Size {
                width: self
                    .menu
                    .width
                    + 4,
                height: self
                    .menu
                    .count
                    + 2,
            },
        }
    }
}

impl Drop for MenuState {
    fn drop(&mut self) {
        let callback = self
            .cb
            .take();
        if let Some(callback) = callback {
            callback(None, UINT_MAX, Key::NONE);
        }
        self.s
            .free();
    }
}

pub struct Menu {
    pub count: u32,
    pub width: u32,
    title_bytes: BString,
    item_storage: Vec<MenuEntry>,
}
#[derive(Clone, Debug)]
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
    /// Borrows the owned title and labels while the screen writer draws the menu.
    pub(crate) fn drawing(&self) -> (&[u8], impl ExactSizeIterator<Item = Option<&[u8]>>) {
        let names = self
            .item_storage
            .iter()
            .map(|item| {
                item.name
                    .as_ref()
                    .map(|name| name.as_slice())
            });
        (&self.title_bytes, names)
    }

    pub(crate) fn new(utf8: &Utf8State, title: &[u8]) -> Self {
        Self {
            count: 0,
            width: format_width(utf8, title),
            title_bytes: BString::from(title),
            item_storage: Vec::new(),
        }
    }

    fn push(&mut self, item: MenuEntry) {
        self.item_storage
            .push(item);
        self.count = self
            .item_storage
            .len() as u32;
    }

    fn initial_choice(&self, starting: i32) -> Option<usize> {
        if starting < 0 {
            return None;
        }
        let backwards = starting as usize
            >= self
                .item_storage
                .len();
        let start = (starting as usize).min(
            self.item_storage
                .len()
                - 1,
        );
        let mut choice = start;
        loop {
            if self.item_storage[choice].selectable() {
                return Some(choice);
            }
            choice = if backwards {
                if choice == 0 {
                    self.item_storage
                        .len()
                        - 1
                } else {
                    choice - 1
                }
            } else {
                (choice + 1)
                    % self
                        .item_storage
                        .len()
            };
            if choice == start {
                return None;
            }
        }
    }

    fn step(&self, choice: Option<usize>, backwards: bool) -> usize {
        let old = choice.unwrap_or(0);
        let mut next = choice;
        loop {
            let index = if backwards {
                match next {
                    None | Some(0) => {
                        self.item_storage
                            .len()
                            - 1
                    }
                    Some(index) => index - 1,
                }
            } else {
                match next {
                    Some(index) => {
                        (index + 1)
                            % self
                                .item_storage
                                .len()
                    }
                    None => 0,
                }
            };
            if self.item_storage[index].selectable() || index == old {
                return index;
            }
            next = Some(index);
        }
    }

    fn page(&self, choice: Option<usize>, backwards: bool) -> usize {
        if backwards {
            let mut index = choice.unwrap_or(0);
            if index < 6 {
                return 0;
            }
            let mut remaining = 5;
            while remaining != 0 {
                index -= 1;
                if index == 0 {
                    break;
                }
                if self.item_storage[index].selectable() {
                    remaining -= 1;
                }
            }
            return index;
        }
        let last = self
            .item_storage
            .len()
            - 1;
        let mut next = choice;
        let mut remaining = 5;
        let mut index;
        loop {
            index = match next {
                Some(index) => (index + 1).min(last),
                None => 0,
            };
            if index == last {
                break;
            }
            if self.item_storage[index].selectable() {
                remaining -= 1;
            }
            if remaining == 0 {
                break;
            }
            next = Some(index);
        }
        while index != 0 && !self.item_storage[index].selectable() {
            index -= 1;
        }
        index
    }

    fn key(
        &self,
        choice: &mut Option<usize>,
        flags: MenuFlags,
        x: u32,
        y: u32,
        event: &KeyEvent,
    ) -> MenuDecision {
        let old = *choice;
        if event
            .key
            .is_mouse()
        {
            let mouse = &event.m;
            let button = mouse.button & MOUSE_MASK_BUTTONS as u32;
            let dragging = mouse.button & MOUSE_MASK_DRAG as u32 != 0;
            let motion = dragging && button == 3;
            let wheel = button == MOUSE_WHEEL_UP as u32 || button == MOUSE_WHEEL_DOWN as u32;
            if flags.contains(MenuFlags::NO_MOUSE) {
                return if button != MOUSE_BUTTON_1 as u32 {
                    MenuDecision::Close
                } else {
                    MenuDecision::Keep
                };
            }
            // The right edge is inclusive in tmux, including the extra border column.
            let inside =
                mouse.x >= x && mouse.x - x <= self.width + 4 && mouse.y > y && mouse.y - y <= self.count;
            let stay_open = flags.contains(MenuFlags::STAY_OPEN);
            if !inside {
                if (!stay_open && !motion && button == 3) || (stay_open && button != 3 && !wheel && !dragging) {
                    return MenuDecision::Close;
                }
                *choice = None;
                return if old.is_some() {
                    MenuDecision::Redraw
                } else {
                    MenuDecision::Keep
                };
            }
            if (!stay_open && !motion && button == 3) || (stay_open && !wheel && !dragging) {
                return MenuDecision::Choose;
            }
            *choice = Some((mouse.y - y - 1) as usize);
            return if *choice != old {
                MenuDecision::Redraw
            } else {
                MenuDecision::Keep
            };
        }
        let key = event
            .key
            .without_flags();
        if let Some(index) = self
            .item_storage
            .iter()
            .position(|item| {
                item.selectable()
                    && key
                        == item
                            .key
                            .without_flags()
            })
        {
            *choice = Some(index);
            return MenuDecision::Choose;
        }
        match u64::from(key) {
            8589934618 | 8589934619 | 107 => *choice = Some(self.step(*choice, true)),
            8589934599 => {
                return if flags.contains(MenuFlags::TAB) {
                    MenuDecision::Close
                } else {
                    MenuDecision::Keep
                };
            }
            9 => {
                if !flags.contains(MenuFlags::TAB) {
                    return MenuDecision::Keep;
                }
                if *choice
                    == Some(
                        self.item_storage
                            .len()
                            - 1,
                    )
                {
                    return MenuDecision::Close;
                }
                *choice = Some(self.step(*choice, false));
            }
            8589934620 | 106 => *choice = Some(self.step(*choice, false)),
            8589934617 | 35184372088930 => *choice = Some(self.page(*choice, true)),
            8589934616 => *choice = Some(self.page(*choice, false)),
            103 | 8589934614 => {
                let mut index = 0;
                while index
                    != self
                        .item_storage
                        .len()
                        - 1
                    && !self.item_storage[index].selectable()
                {
                    index += 1;
                }
                *choice = Some(index);
            }
            71 | 8589934615 => {
                let mut index = self
                    .item_storage
                    .len()
                    - 1;
                while index != 0 && !self.item_storage[index].selectable() {
                    index -= 1;
                }
                *choice = Some(index);
            }
            13 => return MenuDecision::Choose,
            27 | 35184372088923 | 35184372088931 | 35184372088935 | 113 => return MenuDecision::Close,
            _ => return MenuDecision::Keep,
        }
        MenuDecision::Redraw
    }
}

bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct MenuFlags: i32 {
        const NO_MOUSE = MENU_NOMOUSE;
        const TAB = MENU_TAB;
        const STAY_OPEN = MENU_STAYOPEN;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuDecision {
    Keep,
    Redraw,
    Choose,
    Close,
}

pub fn menu_key(core: &CoreState, client: ClientKey, window: WindowKey, event: &KeyEvent) -> i32 {
    let decision = core.with_registry_mut(|registry| {
        let data = registry
            .window_mut(window)?
            .menu
            .as_deref_mut()?;
        Some(
            data.menu
                .key(&mut data.choice, data.flags, data.px, data.py, event),
        )
    });
    let Some(decision) = decision else { return 1 };
    match decision {
        MenuDecision::Keep => return 0,
        MenuDecision::Close => return 1,
        MenuDecision::Redraw => {
            ServerActions::new(core).redraw_window_menu(window);
            return 0;
        }
        MenuDecision::Choose => {}
    }
    let selection = core.with_registry_mut(|registry| {
        let data = registry
            .window_mut(window)?
            .menu
            .as_deref_mut()?;
        let index = data.choice?;
        let item = &data
            .menu
            .item_storage[index];
        if !item.selectable() {
            return Some(Err(i32::from(
                !data
                    .flags
                    .contains(MenuFlags::STAY_OPEN),
            )));
        }
        let key = item.key;
        let command = item
            .command
            .clone();
        let callback = data
            .cb
            .take();
        let event = if data.key != Key::NONE {
            Some(KeyEvent {
                key: data.key,
                m: data.m,
                ..KeyEvent::default()
            })
        } else {
            None
        };
        Some(Ok((callback, index, key, command, data.fs, event)))
    });
    let Some(selection) = selection else { return 1 };
    let (callback, index, key, command, target, saved_event) = match selection {
        Ok(selection) => selection,
        Err(close) => return close,
    };
    if let Some(callback) = callback {
        // No menu borrow survives: the callback can destroy or replace its owner.
        callback(Some(core), index as u32, key);
        return 1;
    }
    let state = Rc::new(QueueState::new(core, Some(&target), saved_event.as_ref(), QueueStateFlags::empty()));
    let command = command.expect("selected menu item has a command");
    if let Err(error) = cmd_parse_and_append(core, &command, None, Some(client), Some(state)) {
        let item = cmdq_get_error(
            error
                .message()
                .to_bytes(),
        );
        core.command_queues()
            .append(Some(client), item);
    }
    1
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

pub(crate) struct MenuItemSpec<'a> {
    pub(crate) name: &'a [u8],
    pub(crate) key: Key,
    pub(crate) command: Option<&'a [u8]>,
}
impl Menu {
    pub(crate) fn add_item(
        &mut self,
        core: &CoreState,
        item: MenuItemSpec<'_>,
        qitem: Option<QueueItemId>,
        client: ClientKey,
        target: Option<&FindState>,
    ) {
        let menu = self;
        let mut key_name = None;
        let mut trimmed_suffix = None;
        let line = item
            .name
            .is_empty();
        if line
            && menu
                .item_storage
                .is_empty()
        {
            return;
        }
        if line
            && menu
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
            menu.push(MenuEntry {
                name: None,
                key: Key::default(),
                command: None,
            });
            return;
        }
        let expand = |text| {
            let mut tree = FormatTree::new_for_keys(core, FormatContext::Jobs, Some(client), qitem, 0, 0);
            match target {
                Some(target) => tree.defaults_by_key(
                    Some(client),
                    target.session_key(),
                    target.winlink_key(),
                    target.pane_key(),
                ),
                None => tree.defaults_by_key(Some(client), None, None, None),
            }
            tree.expand(text)
        };
        let expanded_name = expand(item.name);
        if expanded_name.is_empty() {
            return;
        }
        // C's unsigned subtraction made a client narrower than four columns leave
        // the label untrimmed; there is no drawable label area to constrain here.
        let mut max_width = core
            .with_registry(|registry| {
                registry
                    .client(client)
                    .expect("menu client")
                    .tty
                    .width
            })
            .wrapping_sub(4);
        let name_length = expanded_name.len();
        if expanded_name.first() != Some(&b'-') && item.key != Key::UNKNOWN && item.key != Key::NONE {
            let name = item
                .key
                .name(core.utf8(), false);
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
        let mut owned_name = format_trim_right(core.utf8(), &expanded_name, max_width);
        if let Some(suffix) = trimmed_suffix {
            owned_name.push(suffix);
        }
        if let Some(key_name) = key_name {
            owned_name.extend_from_slice(b"#[default] #[align=right](");
            owned_name.extend_from_slice(&key_name);
            owned_name.push(b')');
        }
        let owned_command = match item.command {
            Some(command) => Some(expand(command)),
            None => None,
        };
        let mut width = format_width(core.utf8(), &owned_name);
        if owned_name.first() == Some(&b'-') {
            width -= 1;
        }
        if width > menu.width {
            menu.width = width;
        }
        menu.push(MenuEntry {
            name: Some(owned_name),
            key: item.key,
            command: owned_command,
        });
    }
}
pub(crate) fn menu_styles(
    core: &crate::app::core::CoreState,
    target: &FindState,
    overrides: &[Option<BString>; 3],
) -> [Cell; 3] {
    let owner = crate::config::options::OptionOwner::Window(
        target
            .window_key()
            .expect("menu missing window"),
    );
    let mut tree = FormatTree::new_for_keys(core, FormatContext::Jobs, None, None, 0, 0);
    tree.defaults_by_key(None, target.session_key(), target.winlink_key(), target.pane_key());
    let mut cells = [grid_default_cell; 3];
    for ((cell, name), override_text) in cells
        .iter_mut()
        .zip([b"menu-style".as_slice(), b"menu-selected-style", b"menu-border-style"])
        .zip(overrides)
    {
        let style = core
            .options(owner)
            .style(name, Some(&mut tree));
        *cell = style
            .unwrap_or_default()
            .cell;
        if let Some(text) = override_text {
            let mut style = Style::from(grid_default_cell);
            if core
                .with_style_hyperlinks(|links| style.parse(links, *cell, text))
                .is_ok()
            {
                cell.foreground = style
                    .cell
                    .foreground;
                cell.background = style
                    .cell
                    .background;
            }
        }
    }
    cells
}

pub fn menu_update(core: &CoreState, data: &mut MenuState, [style, selected, border]: [Cell; 3]) {
    data.style_gc = style;
    data.selected_style_gc = selected;
    data.border_style_gc = border;
    let menu_state = data
        .menu
        .as_mut();
    let mut ctx = ScreenWriter::start(core, &mut data.s);
    ctx.clear_screen(Colour::Default);
    if data.border_lines != BoxLines::BOX_LINES_NONE {
        screen_write_box(
            &mut ctx,
            menu_state.width + 4,
            menu_state.count + 2,
            data.border_lines,
            Some(&data.border_style_gc),
            Some(&menu_state.title_bytes),
        );
    }
    draw_menu(
        &mut ctx,
        menu_state,
        data.choice,
        data.border_lines,
        &data.style_gc,
        Some(&data.border_style_gc),
        &data.selected_style_gc,
    );
    ctx.finish();
}
pub fn menu_close(core: &CoreState, window_key: WindowKey) {
    let menu = core.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)?
            .menu
            .take()
    });
    let Some(menu) = menu else { return };
    // The callback may remove the window or replace its menu.
    drop(menu);
    core.with_registry_mut(|registry| {
        if let Some(window) = registry.window_mut(window_key) {
            redraw_invalidate_scene(window);
        }
    });
    window_update_focus(core, Some(window_key));
    ServerActions::new(core).redraw_window(window_key);
}
pub fn menu_destroy(core: &crate::app::core::CoreState, window: crate::mux::model::WindowKey) {
    let menu = core.with_registry_mut(|registry| {
        registry
            .window_mut(window)
            .and_then(|window| {
                window
                    .menu
                    .take()
            })
    });
    // The completion callback may re-enter the registry.
    drop(menu);
}

impl MenuState {
    pub(crate) fn cursor(&self) -> Point {
        Point {
            x: self.px + 2,
            y: match self.choice {
                None => self.py,
                Some(index) => self.py + 1 + index as u32,
            },
        }
    }

    pub(crate) fn screen(&mut self) -> &mut Screen {
        &mut self.s
    }

    pub(crate) fn resize(&mut self, size: Size) {
        self.px = menu_clip_position(
            self.px,
            self.menu
                .width
                + 4,
            size.width,
        );
        self.py = menu_clip_position(
            self.py,
            self.menu
                .count
                + 2,
            size.height,
        );
    }
}
pub fn menu_display(
    core: &CoreState,
    menu: Menu,
    flags: i32,
    starting_choice: i32,
    event: Option<&KeyEvent>,
    mut px: u32,
    mut py: u32,
    client: ClientKey,
    mut lines: BoxLines,
    style: Option<&[u8]>,
    selected_style: Option<&[u8]>,
    border_style: Option<&[u8]>,
    target: Option<&FindState>,
    cb: Option<Box<dyn FnOnce(Option<&CoreState>, u32, Key)>>,
) -> i32 {
    let window_key = match target {
        Some(target) => target.window_key(),
        None => core.with_registry(|registry| {
            registry
                .client_current_window(client)
                .and_then(|window| window.key)
        }),
    };
    let Some(window_key) = window_key else { return -1 };
    let sx = menu.width + 4;
    let sy = menu.count + 2;
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("menu window");
        px = menu_clip_position(px, sx, window.sx);
        py = menu_clip_position(py, sy, window.sy);
        window.menu_last_px = px;
        window.menu_last_py = py;
    });
    if lines.0 == BoxLines::BOX_LINES_DEFAULT.0 {
        lines = BoxLines(option_number(
            core,
            crate::config::options::OptionOwner::Window(window_key),
            b"menu-border-lines",
        ) as i32);
    }
    let mut owned_menu = Box::new(MenuState {
        flags: MenuFlags::from_bits_retain(flags),
        style: None,
        border_style: None,
        selected_style: None,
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
        menu: Box::new(menu),
        choice: None,
        cb,
    });
    if let Some(event) = event {
        owned_menu.key = event.key;
        owned_menu.m = event.m;
    }
    owned_menu.style = style.map(BString::from);
    owned_menu.selected_style = selected_style.map(BString::from);
    owned_menu.border_style = border_style.map(BString::from);
    if let Some(target) = target {
        cmd_find_copy_state(&mut owned_menu.fs, target);
    } else if !owned_menu
        .fs
        .fill_from_window(core, window_key, FindFlags::empty())
    {
        cmd_find_clear_state(&mut owned_menu.fs, FindFlags::empty());
    }
    owned_menu
        .s
        .init(core, sx, sy, 0);
    if !owned_menu
        .flags
        .contains(MenuFlags::NO_MOUSE)
    {
        owned_menu
            .s
            .mode |= ScreenMode::MOUSE_ALL | ScreenMode::MOUSE_BUTTON;
    }
    owned_menu
        .s
        .mode
        .remove(ScreenMode::CURSOR);
    if owned_menu
        .flags
        .contains(MenuFlags::NO_MOUSE)
    {
        owned_menu.choice = owned_menu
            .menu
            .initial_choice(starting_choice);
    }
    menu_close(core, window_key);
    let mut owned_menu = Some(owned_menu);
    let installed = core.with_registry_mut(|registry| {
        let Some(window) = registry.window_mut(window_key) else {
            return false;
        };
        window.menu = owned_menu.take();
        redraw_invalidate_scene(window);
        true
    });
    if !installed {
        return -1;
    }
    window_update_focus(core, Some(window_key));
    ServerActions::new(core).redraw_window(window_key);
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use bstr::BString;

    mod ownership {
        use super::*;

        /// Given owned menu entries, when drawing is projected, then separators and disabled labels stay ordered.
        #[test]
        fn drawing_keeps_owned_labels_and_separator_positions() {
            // Given
            let mut menu = Menu::new(&Utf8State::default(), b"menu-\xff");
            for name in [Some(b"first".as_slice()), None, Some(b"-disabled".as_slice())] {
                menu.push(entry(name));
            }

            // When
            let (title, labels) = menu.drawing();
            let labels: Vec<_> = labels.collect();

            // Then
            assert_eq!(title, b"menu-\xff", "title: {title:?}");
            assert_eq!(labels, [Some(b"first".as_slice()), None, Some(b"-disabled".as_slice())]);
            assert_eq!(menu.count, 3, "all entries contribute to menu height");
        }

        /// Given a non-UTF-8 menu title, when constructed, then its original bytes are owned.
        #[test]
        fn title_keeps_non_utf8_bytes() {
            // Given
            let mut title = b"menu-\xff".to_vec();
            // When
            let menu = Menu::new(&Utf8State::default(), &title);
            title.fill(b'x');
            // Then
            assert_eq!(
                menu.title_bytes
                    .as_slice(),
                b"menu-\xff"
            );
        }

        /// Given a menu completion callback, when its owner is dropped, then cancellation fires once.
        #[test]
        fn teardown_delivers_the_cancel_key_once() {
            // Given
            let calls = Rc::new(std::cell::RefCell::new(Vec::new()));
            let observed = Rc::clone(&calls);
            let state = MenuState {
                flags: MenuFlags::empty(),
                style: None,
                border_style: None,
                selected_style: None,
                style_gc: Cell::default(),
                border_style_gc: Cell::default(),
                selected_style_gc: Cell::default(),
                border_lines: BoxLines::BOX_LINES_DEFAULT,
                fs: FindState::default(),
                key: Key::NONE,
                m: MouseEvent::default(),
                s: Screen::default(),
                px: 0,
                py: 0,
                menu: Box::new(Menu::new(&Utf8State::default(), b"title")),
                choice: None,
                cb: Some(Box::new(move |_, index, key| {
                    observed
                        .borrow_mut()
                        .push((index, key))
                })),
            };
            // When
            drop(state);
            // Then
            assert_eq!(*calls.borrow(), [(UINT_MAX, Key::NONE)]);
        }
    }

    fn entry(name: Option<&[u8]>) -> MenuEntry {
        MenuEntry {
            name: name.map(BString::from),
            key: Key::NONE,
            command: None,
        }
    }

    fn menu_fixture() -> Menu {
        let mut menu = Menu {
            count: 0,
            width: 6,
            title_bytes: BString::default(),
            item_storage: Vec::new(),
        };
        for name in [Some(b"one".as_slice()), None, Some(b"-disabled".as_slice()), Some(b"four".as_slice())] {
            menu.push(entry(name));
        }
        menu
    }

    #[test]
    fn navigation_skips_disabled_entries_and_keeps_tab_close_timing() {
        let menu = menu_fixture();
        let mut choice = None;
        let mut event = KeyEvent {
            key: Key::DOWN,
            ..KeyEvent::default()
        };
        assert_eq!(menu.key(&mut choice, MenuFlags::empty(), 0, 0, &event), MenuDecision::Redraw);
        assert_eq!(choice, Some(0));
        assert_eq!(menu.key(&mut choice, MenuFlags::empty(), 0, 0, &event), MenuDecision::Redraw);
        assert_eq!(choice, Some(3));
        event.key = Key::from_char('\t');
        assert_eq!(menu.key(&mut choice, MenuFlags::TAB, 0, 0, &event), MenuDecision::Close);
        assert_eq!(choice, Some(3));
        assert_eq!(menu.initial_choice(2), Some(3));
        assert_eq!(menu.initial_choice(99), Some(3));
    }

    #[test]
    fn pointer_motion_only_highlights_and_release_selects_the_previous_choice() {
        let menu = menu_fixture();
        let mut choice = None;
        let mut event = KeyEvent {
            key: Key::MOUSE,
            ..KeyEvent::default()
        };
        event
            .m
            .x = 10;
        event
            .m
            .y = 6;
        event
            .m
            .button = (MOUSE_MASK_DRAG | 3) as u32;
        assert_eq!(menu.key(&mut choice, MenuFlags::empty(), 4, 5, &event), MenuDecision::Redraw);
        assert_eq!(choice, Some(0));
        event
            .m
            .y = 9;
        event
            .m
            .button = 3;
        assert_eq!(menu.key(&mut choice, MenuFlags::empty(), 4, 5, &event), MenuDecision::Choose);
        assert_eq!(choice, Some(0));
        event
            .m
            .x = 15;
        assert_eq!(menu.key(&mut choice, MenuFlags::empty(), 4, 5, &event), MenuDecision::Close);
        event
            .m
            .button = (MOUSE_MASK_DRAG | 3) as u32;
        assert_eq!(menu.key(&mut choice, MenuFlags::empty(), 4, 5, &event), MenuDecision::Redraw);
        assert_eq!(choice, None);
    }

    #[test]
    fn page_and_endpoint_navigation_preserve_unselectable_boundary_rows() {
        let menu = menu_fixture();
        assert_eq!(menu.page(Some(3), true), 0);
        assert_eq!(menu.page(None, false), 3);
        let disabled = Menu {
            item_storage: vec![entry(None), entry(Some(b"-disabled"))],
            count: 2,
            ..menu_fixture()
        };
        assert_eq!(disabled.step(None, false), 0);
        assert_eq!(disabled.step(None, true), 0);
        assert_eq!(disabled.initial_choice(0), None);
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

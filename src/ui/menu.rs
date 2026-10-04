use crate::app::core::CoreState;
use crate::app::server_actions::ServerActions;
pub use crate::app::server_client::KeyEvent;
use crate::command::cmd_find::FindFlags;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_parse::cmd_parse_and_append;
use crate::command::cmd_queue::cmdq_get_error;
use crate::command::cmd_queue::{QueueItemId, QueueState, QueueStateFlags};
use crate::config::options::number as option_number;
pub use crate::format::FormatTree;
use crate::format::draw::{format_trim_right, format_width};
use crate::format::{FormatContext, FormatFlags, FormatTag};
use crate::geometry::{Point, Rect, Size};
use crate::mux::model::{ClientKey, WindowKey};
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, GRID_DEFAULT_CELL};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::draw_menu;
use crate::terminal::style::Style;
use crate::terminal::tty_keys::{MouseEvent, mouse_button};
use crate::terminal::utf8::Utf8State;
use bitflags::bitflags;
use bstr::BString;
use std::rc::Rc;

pub use crate::config::key_string::Key;

pub(crate) type MenuCallback = Box<dyn FnOnce(Option<&CoreState>, u32, Key)>;

pub struct MenuState {
    flags: MenuFlags,
    style: Option<BString>,
    border_style: Option<BString>,
    selected_style: Option<BString>,
    style_gc: Cell,
    border_style_gc: Cell,
    selected_style_gc: Cell,
    border_lines: BoxLines,
    fs: FindState,
    key: Key,
    m: MouseEvent,
    s: Screen,
    px: u32,
    py: u32,
    menu: Box<Menu>,
    choice: Option<usize>,
    cb: Option<MenuCallback>,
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
            callback(None, u32::MAX, Key::NONE);
        }
        self.s
            .free();
    }
}

pub struct Menu {
    count: u32,
    width: u32,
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
    pub(crate) fn count(&self) -> u32 {
        self.count
    }

    pub(crate) fn width(&self) -> u32 {
        self.width
    }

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
            let button = mouse.button & mouse_button::BUTTON_MASK;
            let dragging = mouse.button & mouse_button::DRAG != 0;
            let motion = dragging && button == 3;
            let wheel = button == mouse_button::WHEEL_UP || button == mouse_button::WHEEL_DOWN;
            if flags.contains(MenuFlags::NO_MOUSE) {
                return if button != mouse_button::LEFT {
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
    /// Input and dismissal policies shared by menu creation and key handling.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct MenuFlags: u8 {
        const NO_MOUSE = 0x1;
        const TAB = 0x2;
        const STAY_OPEN = 0x4;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuDecision {
    Keep,
    Redraw,
    Choose,
    Close,
}

/// Returns whether the menu should close after processing the key and its completion callback.
pub(crate) fn menu_key(core: &CoreState, client: ClientKey, window: WindowKey, event: &KeyEvent) -> bool {
    let decision = core.with_registry_mut(|registry| {
        let data = registry
            .window_mut(window)?
            .menu_mut()
            .as_deref_mut()?;
        Some(
            data.menu
                .key(&mut data.choice, data.flags, data.px, data.py, event),
        )
    });
    let Some(decision) = decision else { return true };
    match decision {
        MenuDecision::Keep => return false,
        MenuDecision::Close => return true,
        MenuDecision::Redraw => {
            ServerActions::new(core).redraw_window_menu(window);
            return false;
        }
        MenuDecision::Choose => {}
    }
    let selection = core.with_registry_mut(|registry| {
        let data = registry
            .window_mut(window)?
            .menu_mut()
            .as_deref_mut()?;
        let index = data.choice?;
        let item = &data
            .menu
            .item_storage[index];
        if !item.selectable() {
            return Some(Err(!data
                .flags
                .contains(MenuFlags::STAY_OPEN)));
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
    let Some(selection) = selection else { return true };
    let (callback, index, key, command, target, saved_event) = match selection {
        Ok(selection) => selection,
        Err(close) => return close,
    };
    if let Some(callback) = callback {
        // No menu borrow survives: the callback can destroy or replace its owner.
        callback(Some(core), index as u32, key);
        return true;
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
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoxLines(i32);
impl BoxLines {
    pub const BOX_LINES_DEFAULT: Self = Self(-1);
    pub const BOX_LINES_SINGLE: Self = Self(0);
    pub const BOX_LINES_DOUBLE: Self = Self(1);
    pub const BOX_LINES_HEAVY: Self = Self(2);
    pub const BOX_LINES_SIMPLE: Self = Self(3);
    pub const BOX_LINES_ROUNDED: Self = Self(4);
    pub const BOX_LINES_PADDED: Self = Self(5);
    pub const BOX_LINES_NONE: Self = Self(6);

    /// The number stored by the menu and popup border-line options.
    pub(crate) const fn choice(self) -> i64 {
        self.0 as i64
    }

    /// Unknown option values leave drawn cells unchanged, including after the original narrowing.
    pub(crate) fn from_option(choice: i64) -> Self {
        Self::try_from(choice).unwrap_or_else(|choice| Self(choice as i32))
    }
}

impl TryFrom<i64> for BoxLines {
    type Error = i64;

    fn try_from(choice: i64) -> Result<Self, Self::Error> {
        match choice {
            -1..=6 => Ok(Self(choice as i32)),
            _ => Err(choice),
        }
    }
}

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
            let mut tree = FormatTree::new_for_keys(
                core,
                FormatContext::Jobs,
                Some(client),
                qitem,
                FormatTag::None,
                FormatFlags::empty(),
            );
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
                    .tty()
                    .size()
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
        let owned_command = item
            .command
            .map(expand);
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
    let mut tree =
        FormatTree::new_for_keys(core, FormatContext::Jobs, None, None, FormatTag::None, FormatFlags::empty());
    tree.defaults_by_key(None, target.session_key(), target.winlink_key(), target.pane_key());
    let mut cells = [GRID_DEFAULT_CELL; 3];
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
            let mut style = Style::from(GRID_DEFAULT_CELL);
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

impl MenuState {
    /// Commits already expanded styles and redraws the menu's owned screen without callbacks.
    pub(crate) fn update(&mut self, core: &CoreState, [style, selected, border]: [Cell; 3]) {
        self.style_gc = style;
        self.selected_style_gc = selected;
        self.border_style_gc = border;
        let menu_state = self
            .menu
            .as_mut();
        let mut ctx = ScreenWriter::start(core, &mut self.s);
        ctx.clear_screen(Colour::Default);
        if self.border_lines != BoxLines::BOX_LINES_NONE {
            ctx.draw_box(
                menu_state.width + 4,
                menu_state.count + 2,
                self.border_lines,
                Some(&self.border_style_gc),
                Some(&menu_state.title_bytes),
            );
        }
        draw_menu(
            &mut ctx,
            menu_state,
            self.choice,
            self.border_lines,
            &self.style_gc,
            Some(&self.border_style_gc),
            &self.selected_style_gc,
        );
        ctx.finish();
    }
}
pub fn menu_close(core: &CoreState, window_key: WindowKey) {
    let menu = core.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)?
            .menu_mut()
            .take()
    });
    let Some(menu) = menu else { return };
    // The callback may remove the window or replace its menu.
    drop(menu);
    core.with_registry_mut(|registry| {
        if let Some(window) = registry.window_mut(window_key) {
            window.bump_redraw_scene_generation();
        }
    });
    core.windows()
        .update_focus(Some(window_key));
    ServerActions::new(core).redraw_window(window_key);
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
/// Input data for installing a menu in its target window.
pub(crate) struct MenuDisplayOptions<'a> {
    pub(crate) flags: MenuFlags,
    pub(crate) starting_choice: i32,
    pub(crate) event: Option<&'a KeyEvent>,
    pub(crate) position: Point,
    pub(crate) lines: BoxLines,
    pub(crate) styles: [Option<&'a [u8]>; 3],
    pub(crate) target: Option<&'a FindState>,
    pub(crate) callback: Option<MenuCallback>,
}

/// Installs a menu, or returns `None` if its window is absent or disappears during replacement.
pub(crate) fn menu_display(
    core: &CoreState,
    menu: Menu,
    client: ClientKey,
    options: MenuDisplayOptions<'_>,
) -> Option<()> {
    let window_key = match options.target {
        Some(target) => target.window_key(),
        None => core.with_registry(|registry| {
            registry
                .client_current_window(client)
                .and_then(|window| window.key())
        }),
    }?;
    let sx = menu.width + 4;
    let sy = menu.count + 2;
    let mut position = options.position;
    let mut lines = options.lines;
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("menu window");
        let size = window.size();
        position.x = menu_clip_position(position.x, sx, size.width);
        position.y = menu_clip_position(position.y, sy, size.height);
        window.set_menu_last(position);
    });
    if lines == BoxLines::BOX_LINES_DEFAULT {
        lines = BoxLines::from_option(option_number(
            core,
            crate::config::options::OptionOwner::Window(window_key),
            b"menu-border-lines",
        ));
    }
    let mut owned_menu = Box::new(MenuState {
        flags: options.flags,
        style: options.styles[0].map(BString::from),
        border_style: options.styles[2].map(BString::from),
        selected_style: options.styles[1].map(BString::from),
        style_gc: Cell::default(),
        border_style_gc: Cell::default(),
        selected_style_gc: Cell::default(),
        border_lines: lines,
        fs: FindState::default(),
        key: Key::NONE,
        m: MouseEvent::default(),
        s: Screen::default(),
        px: position.x,
        py: position.y,
        menu: Box::new(menu),
        choice: None,
        cb: options.callback,
    });
    if let Some(event) = options.event {
        owned_menu.key = event.key;
        owned_menu.m = event.m;
    }
    if let Some(target) = options.target {
        owned_menu
            .fs
            .copy_from(target);
    } else if !owned_menu
        .fs
        .fill_from_window(core, window_key, FindFlags::empty())
    {
        owned_menu
            .fs
            .clear(FindFlags::empty());
    }
    owned_menu
        .s
        .init(core, sx, sy, 0);
    let mouse_enabled = !owned_menu
        .flags
        .contains(MenuFlags::NO_MOUSE);
    if mouse_enabled {
        owned_menu
            .s
            .insert_mode(ScreenMode::MOUSE_ALL | ScreenMode::MOUSE_BUTTON);
    }
    owned_menu
        .s
        .remove_mode(ScreenMode::CURSOR);
    if !mouse_enabled {
        owned_menu.choice = owned_menu
            .menu
            .initial_choice(options.starting_choice);
    }
    menu_close(core, window_key);
    let mut owned_menu = Some(owned_menu);
    let installed = core.with_registry_mut(|registry| {
        let Some(window) = registry.window_mut(window_key) else {
            return false;
        };
        window.install_menu(
            owned_menu
                .take()
                .unwrap(),
        );
        window.bump_redraw_scene_generation();
        true
    });
    if !installed {
        return None;
    }
    core.windows()
        .update_focus(Some(window_key));
    ServerActions::new(core).redraw_window(window_key);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bstr::BString;

    mod border_choices {
        use super::*;
        use crate::terminal::grid::CellAttributes;
        use crate::terminal::screen_write::BorderCellType;
        use crate::terminal::utf8::Utf8Char;

        #[test]
        fn each_style_keeps_its_option_choice() {
            let styles = [
                BoxLines::BOX_LINES_DEFAULT,
                BoxLines::BOX_LINES_SINGLE,
                BoxLines::BOX_LINES_DOUBLE,
                BoxLines::BOX_LINES_HEAVY,
                BoxLines::BOX_LINES_SIMPLE,
                BoxLines::BOX_LINES_ROUNDED,
                BoxLines::BOX_LINES_PADDED,
                BoxLines::BOX_LINES_NONE,
            ];
            for (index, style) in styles
                .into_iter()
                .enumerate()
            {
                let choice = index as i64 - 1;
                assert_eq!(style.choice(), choice);
                assert_eq!(BoxLines::try_from(choice), Ok(style));
                assert_eq!(BoxLines::from_option(choice), style);
            }
        }

        #[test]
        fn unknown_styles_leave_the_border_cell_unchanged() {
            let template = Cell {
                character: Utf8Char::from_byte(b'!'),
                attributes: CellAttributes::BRIGHT | CellAttributes::CHARSET,
                ..GRID_DEFAULT_CELL
            };
            let mut cell = template;
            BorderCellType::DownRight.set_box_cell(BoxLines::from_option(99), &mut cell);
            assert_eq!(cell, template);
        }

        #[test]
        fn unknown_option_choices_are_rejected() {
            for choice in [-2, 7, 99, i64::MAX] {
                assert_eq!(BoxLines::try_from(choice), Err(choice));
            }
        }

        /// Given each border style, when a menu redraws, then its bottom edge keeps the drawn bytes.
        #[test]
        fn menu_redraw_keeps_every_border_style() {
            let options = crate::terminal::screen_write::test_support::ScreenOptions::install();
            let core = options.core();
            let mut screen = Screen::default();
            screen.init(core, 5, 2, 0);
            let mut state = MenuState {
                flags: MenuFlags::empty(),
                style: None,
                border_style: None,
                selected_style: None,
                style_gc: Cell::default(),
                border_style_gc: Cell::default(),
                selected_style_gc: Cell::default(),
                border_lines: BoxLines::BOX_LINES_SINGLE,
                fs: FindState::default(),
                key: Key::NONE,
                m: MouseEvent::default(),
                s: screen,
                px: 0,
                py: 0,
                menu: Box::new(Menu::new(core.utf8(), b" ")),
                choice: None,
                cb: None,
            };
            for (lines, bytes, charset) in [
                (BoxLines::BOX_LINES_DEFAULT, "mqqqj", true),
                (BoxLines::BOX_LINES_SINGLE, "mqqqj", true),
                (BoxLines::BOX_LINES_DOUBLE, "╚═══╝", false),
                (BoxLines::BOX_LINES_HEAVY, "┗━━━┛", false),
                (BoxLines::BOX_LINES_SIMPLE, "+---+", false),
                (BoxLines::BOX_LINES_ROUNDED, "╰───╯", false),
                (BoxLines::BOX_LINES_PADDED, "     ", false),
                (BoxLines::BOX_LINES_NONE, "     ", false),
            ] {
                state.border_lines = lines;
                state.update(core, [Cell::default(); 3]);
                let mut drawn = Vec::new();
                for column in 0..5 {
                    let cell = state
                        .s
                        .grid()
                        .view_cell(column, 1);
                    drawn.extend_from_slice(
                        cell.character
                            .as_bytes(),
                    );
                    assert_eq!(
                        cell.attributes
                            .contains(CellAttributes::CHARSET),
                        charset
                    );
                }
                assert_eq!(drawn, bytes.as_bytes());
            }
        }
    }

    mod key_dispatch {
        use super::*;

        /// Given an installed menu, when keys keep, redraw or select it, then only dismissal reports close.
        #[test]
        fn navigation_keeps_the_menu_and_selection_runs_the_callback_once() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = crate::terminal::input::test_support::PaneFixture::new(1);
            let core = fixture.core();
            let (client, window) = core.with_registry(|registry| {
                let client = registry.client_keys()[0];
                let window = registry
                    .client_current_window(client)
                    .unwrap();
                (
                    client,
                    window
                        .key()
                        .unwrap(),
                )
            });
            let selected = Rc::new(std::cell::Cell::new(false));
            let observed = Rc::clone(&selected);
            let installed = menu_display(
                core,
                menu_fixture(),
                client,
                MenuDisplayOptions {
                    flags: MenuFlags::NO_MOUSE,
                    starting_choice: 0,
                    event: None,
                    position: Point::default(),
                    lines: BoxLines::BOX_LINES_SINGLE,
                    styles: [None; 3],
                    target: None,
                    callback: Some(Box::new(move |core, index, key| {
                        assert!(core.is_some());
                        assert_eq!((index, key), (3, Key::NONE));
                        assert!(!observed.replace(true), "selection callback repeated");
                    })),
                },
            );
            assert_eq!(installed, Some(()));
            // When / Then
            for (key, close) in [(Key::from_char('x'), false), (Key::DOWN, false), (Key::from_char('\r'), true)]
            {
                let event = KeyEvent {
                    key,
                    ..KeyEvent::default()
                };
                assert_eq!(menu_key(core, client, window, &event), close);
            }
            assert!(selected.get(), "selection callback was not delivered");
            menu_close(core, window);
            assert!(menu_key(core, client, window, &KeyEvent::default()));
        }
    }

    mod display {
        use super::*;

        /// Given no current window, when a menu is displayed, then installation fails without creating state.
        #[test]
        fn missing_window_does_not_install_a_menu() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = crate::app::server_client::test_support::register_test_client(&core, b"menu-missing");
            // When
            let result = menu_display(
                &core,
                menu_fixture(),
                client,
                MenuDisplayOptions {
                    flags: MenuFlags::empty(),
                    starting_choice: 0,
                    event: None,
                    position: Point::default(),
                    lines: BoxLines::BOX_LINES_SINGLE,
                    styles: [None; 3],
                    target: None,
                    callback: None,
                },
            );
            // Then
            assert_eq!(result, None);
        }

        /// Given an attached client, when mouse input is disabled, then installation selects the next usable row.
        #[test]
        fn mouse_flags_control_initial_selection_and_screen_mode() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = crate::terminal::input::test_support::PaneFixture::new(1);
            let core = fixture.core();
            let (client, window) = core.with_registry(|registry| {
                let client = registry.client_keys()[0];
                (
                    client,
                    registry
                        .client_current_window(client)
                        .unwrap()
                        .key()
                        .unwrap(),
                )
            });
            for (flags, expected) in [(MenuFlags::empty(), None), (MenuFlags::NO_MOUSE, Some(3))] {
                // When
                let result = menu_display(
                    core,
                    menu_fixture(),
                    client,
                    MenuDisplayOptions {
                        flags,
                        starting_choice: 2,
                        event: None,
                        position: Point {
                            x: 99,
                            y: 99,
                        },
                        lines: BoxLines::BOX_LINES_SINGLE,
                        styles: [None; 3],
                        target: None,
                        callback: None,
                    },
                );
                // Then
                assert_eq!(result, Some(()));
                core.with_registry(|registry| {
                    let menu = registry
                        .window(window)
                        .unwrap()
                        .menu()
                        .unwrap();
                    assert_eq!(menu.choice, expected);
                    assert_eq!(
                        menu.s
                            .mode()
                            .contains(ScreenMode::MOUSE_ALL),
                        flags.is_empty()
                    );
                    assert_eq!((menu.px, menu.py), (10, 0));
                });
            }
            menu_close(core, window);
        }

        /// Given a release outside a menu, when stay-open is enabled, then the release does not dismiss it.
        #[test]
        fn stay_open_keeps_outside_mouse_releases() {
            // Given
            let menu = menu_fixture();
            let event = KeyEvent {
                key: Key::MOUSE,
                m: MouseEvent {
                    x: 99,
                    y: 99,
                    button: 3,
                    ..MouseEvent::default()
                },
                ..KeyEvent::default()
            };
            // When / Then
            assert_eq!(menu.key(&mut None, MenuFlags::empty(), 0, 0, &event), MenuDecision::Close);
            assert_eq!(menu.key(&mut None, MenuFlags::STAY_OPEN, 0, 0, &event), MenuDecision::Keep);
            assert_eq!(menu.key(&mut None, MenuFlags::NO_MOUSE, 0, 0, &event), MenuDecision::Close);
        }
    }

    mod redraw {
        use super::*;

        /// Given a menu with one item, when redrawn, then the configured styles and label reach its owned screen.
        #[test]
        fn update_commits_styles_and_draws_the_item_label() {
            // Given
            let options = crate::terminal::screen_write::test_support::ScreenOptions::install();
            let core = options.core();
            let mut menu = Menu::new(core.utf8(), b"");
            let client = crate::app::server_client::test_support::register_test_client(core, b"menu-redraw");
            menu.add_item(
                core,
                MenuItemSpec {
                    name: b"item",
                    key: Key::NONE,
                    command: None,
                },
                None,
                client,
                None,
            );
            let mut screen = Screen::default();
            screen.init(core, 8, 3, 0);
            let mut state = MenuState {
                flags: MenuFlags::empty(),
                style: None,
                border_style: None,
                selected_style: None,
                style_gc: Cell::default(),
                border_style_gc: Cell::default(),
                selected_style_gc: Cell::default(),
                border_lines: BoxLines::BOX_LINES_NONE,
                fs: FindState::default(),
                key: Key::NONE,
                m: MouseEvent::default(),
                s: screen,
                px: 0,
                py: 0,
                menu: Box::new(menu),
                choice: None,
                cb: None,
            };
            let style = Cell {
                foreground: Colour::Palette(3),
                ..Cell::default()
            };
            let styles = [style, Cell::default(), Cell::default()];
            // When
            state.update(core, styles);
            // Then
            assert_eq!([state.style_gc, state.selected_style_gc, state.border_style_gc], styles);
            let mut text = Vec::new();
            for column in 0..8 {
                text.extend_from_slice(
                    state
                        .s
                        .grid()
                        .view_cell(column, 1)
                        .character
                        .as_bytes(),
                );
            }
            assert!(
                text.windows(4)
                    .any(|bytes| bytes == b"item"),
                "menu row {text:?}"
            );
        }
    }

    mod commands {
        use super::*;

        /// Given absent, empty and byte commands, when added, then expansion preserves their distinct values.
        #[test]
        fn expansion_keeps_absent_empty_and_non_utf8_commands_distinct() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = crate::app::server_client::test_support::register_test_client(&core, b"menu-client");
            let mut menu = Menu::new(core.utf8(), b"menu");
            let commands = [None, Some(b"".as_slice()), Some(b"#{client_name}-\xff".as_slice())];

            // When
            for command in commands {
                menu.add_item(
                    &core,
                    MenuItemSpec {
                        name: b"item",
                        key: Key::NONE,
                        command,
                    },
                    None,
                    client,
                    None,
                );
            }

            // Then
            let commands: Vec<_> = menu
                .item_storage
                .iter()
                .map(|item| {
                    item.command
                        .as_ref()
                        .map(|command| command.as_slice())
                })
                .collect();
            assert_eq!(commands, [None, Some(b"".as_slice()), Some(b"menu-client-\xff".as_slice())]);
        }
    }

    mod ownership {
        use super::*;

        /// Given a styled title, when an empty menu is created, then style markers do not contribute to width.
        #[test]
        fn an_empty_menu_takes_its_width_from_the_title() {
            // Given
            let utf8 = Utf8State::default();

            // When
            let menu = Menu::new(&utf8, b"#[bold]title");

            // Then
            assert_eq!(menu.count, 0);
            assert_eq!(menu.width, 5);
            assert_eq!(
                menu.drawing()
                    .1
                    .len(),
                0
            );
        }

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
            assert_eq!(*calls.borrow(), [(u32::MAX, Key::NONE)]);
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
            .button = mouse_button::DRAG | 3;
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
            .button = mouse_button::DRAG | 3;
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

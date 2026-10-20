use super::menu_commands::MenuSubmission;
use super::menu_state::{MenuContinuation, MenuState};
use crate::emulator::screen::ScreenMode;
use crate::format::FormatTree;
use crate::format::draw::{format_trim_right, format_width};
use crate::format::{FormatContext, FormatFlags, FormatTag};
use crate::kernel::border::BoxLines;
use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
use crate::kernel::geometry::{Point, Size};
use crate::kernel::model_key::{ClientKey, WindowKey};
use crate::kernel::mouse::{MouseEvent, mouse_button};
use crate::kernel::queue_item::QueueItemId;
use crate::kernel::style::Style;
use crate::kernel::target::ResolvedTarget;
use crate::mux::SessionChoice;
use crate::text::width::WidthTable;
use crate::ui::UiBorrow;
use bitflags::bitflags;
use bstr::BString;

use crate::kernel::key::Key;

/// Current menu input; mouse coordinates are borrowed only during synchronous dispatch or installation.
#[derive(Clone, Copy)]
pub struct MenuKeyInput<'a> {
    pub key: Key,
    pub mouse: &'a MouseEvent,
}

/// Owned title and ordered rows, mirroring `struct menu`.
/// `count` matches the stored row count; item width excludes the title and box padding.
/// Labels and commands retain their original bytes, including non-UTF-8 data.
pub struct Menu {
    count: u32,
    width: u32,
    item_width: u32,
    title_bytes: BString,
    item_storage: Vec<MenuEntry>,
}
#[derive(Clone, Debug)]
/// An owned, expanded `struct menu_item`: an absent label is a separator, and a
/// leading `-` disables selection. A command is optional when completion uses a continuation.
struct MenuEntry {
    name: Option<BString>,
    key: Key,
    command: Option<BString>,
}

impl MenuEntry {
    /// Applies the enabled-row rule from `menu_key()` without decoding the label bytes.
    fn selectable(&self) -> bool {
        self.name
            .as_ref()
            .is_some_and(|name| name.first() != Some(&b'-'))
    }
}

impl Menu {
    /// Borrows the owned title bytes for border drawing.
    pub(crate) fn title_bytes(&self) -> &BString {
        &self.title_bytes
    }

    /// Stored row count, including separators and disabled rows, used as the menu's content height.
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Content columns excluding padding/borders; only bordered menus reserve width for the title.
    pub(crate) fn content_width(&self, lines: BoxLines) -> u32 {
        if lines == BoxLines::BOX_LINES_NONE {
            self.item_width
        } else {
            self.width
        }
    }

    /// Displayed bounds from `menu_get_size()`: borderless menus omit the title and border cells.
    pub fn size(&self, lines: BoxLines) -> Size {
        let border = u32::from(lines != BoxLines::BOX_LINES_NONE);
        Size {
            width: self.content_width(lines) + 2 + 2 * border,
            height: self.count + 2 * border,
        }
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

    /// Port of `menu_create()`: owns the title and starts an empty menu at its formatted width.
    pub fn new(widths: &WidthTable, title: &[u8]) -> Self {
        Self {
            count: 0,
            width: format_width(widths, title),
            item_width: 0,
            title_bytes: BString::from(title),
            item_storage: Vec::new(),
        }
    }

    /// Commits a prepared row and synchronizes the height count with storage.
    /// The caller has already accounted for the row's width and separator policy.
    fn push(&mut self, item: MenuEntry) {
        self.item_storage
            .push(item);
        self.count = self
            .item_storage
            .len() as u32;
    }

    /// Initial-selection phase of `menu_display()` for a nonempty mouse-disabled menu.
    /// Negative starts leave no choice; out-of-range starts search backward from the last row,
    /// other starts search forward with wrap. Returns `None` if no row is selectable.
    pub(crate) fn initial_choice(&self, starting: i32) -> Option<usize> {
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

    /// Single-row navigation from `menu_key()` over a nonempty menu and a valid or absent choice.
    /// Wraps and skips disabled/separator rows, stopping at the old row (or zero) if none is enabled.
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

    /// Five-enabled-row paging from `menu_key()` over a nonempty menu and a valid or absent choice.
    /// Does not wrap: upward paging may retain the unselectable first row, while downward paging
    /// retreats from an unselectable landing row toward zero.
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

    /// Input-decision phase of `menu_key()` for a nonempty menu and a valid or absent choice.
    /// Mouse input is exclusive; enabled accelerators precede navigation. Only updates `choice`
    /// and returns the action for the caller, without rendering, queueing commands or callbacks.
    pub(crate) fn key(
        &self,
        choice: &mut Option<usize>,
        flags: MenuFlags,
        x: u32,
        y: u32,
        lines: BoxLines,
        event: MenuKeyInput<'_>,
    ) -> MenuDecision {
        // Step 1: mouse policy is exclusive, so keyboard accelerators cannot reinterpret a mouse key.
        if event
            .key
            .is_mouse()
        {
            return self.mouse_key(choice, flags, x, y, lines, event.mouse);
        }
        let key = event
            .key
            .without_flags();
        // Step 2: enabled accelerators win over navigation and dismissal keys.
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
        // Step 3: apply keyboard navigation only after no accelerator matched.
        self.navigation_key(choice, flags, key)
    }

    /// Navigation/dismissal phase of `menu_key()` after mouse and accelerator handling.
    /// Requires a nonempty menu and a valid or absent choice; mutates only the selected row.
    fn navigation_key(&self, choice: &mut Option<usize>, flags: MenuFlags, key: Key) -> MenuDecision {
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

    /// Mouse-decision phase of `menu_key()` with coordinates already translated to the window.
    /// NO_MOUSE leaves the choice unchanged; outside highlights clear it unless closing.
    /// Selection uses the previous choice before any pointer-row update. Motion without a held
    /// button only highlights, and STAY_OPEN retains its distinct press/release policy.
    fn mouse_key(
        &self,
        choice: &mut Option<usize>,
        flags: MenuFlags,
        x: u32,
        y: u32,
        lines: BoxLines,
        mouse: &MouseEvent,
    ) -> MenuDecision {
        let old = *choice;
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
        let border = u32::from(lines != BoxLines::BOX_LINES_NONE);
        let size = self.size(lines);
        let inside = mouse.x >= x
            && mouse.x < x + size.width
            && mouse.y >= y + border
            && mouse.y < y + border + self.count;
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
        *choice = Some((mouse.y - y - border) as usize);
        if *choice != old {
            MenuDecision::Redraw
        } else {
            MenuDecision::Keep
        }
    }
    /// Port of `menu_add_item()`: expands a label and optional command for a registered client.
    /// Suppresses leading/repeated separators and labels that expand empty, trims to the client
    /// width, appends a fitting accelerator label, then commits the owned row and content width.
    /// Format expansion may access jobs; borrowed inputs are not retained.
    pub fn add_item(
        &mut self,
        ui: UiBorrow<'_>,
        item: MenuItemSpec<'_>,
        qitem: Option<QueueItemId>,
        client: ClientKey,
        target: Option<&ResolvedTarget>,
    ) {
        // Step 1: reject redundant separators before running any format expansion.
        let menu = self;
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
        // Step 2: expand the label first; an empty result must not reserve a row or expand its command.
        let expand = |text| {
            let mut tree = FormatTree::new_for_keys(
                ui.formats(),
                FormatContext::Jobs,
                Some(client),
                qitem,
                FormatTag::None,
                FormatFlags::empty(),
            );
            match target {
                Some(target) => tree.defaults_by_key(Some(client), target.session, target.winlink, target.pane),
                None => tree.defaults_by_key(Some(client), None, None, None),
            }
            tree.expand(text)
        };
        let expanded_name = expand(item.name);
        if expanded_name.is_empty() {
            return;
        }
        let owned_name = Self::format_item_label(ui, client, &expanded_name, item.key);
        // Step 3: expand the command and commit width/count only for a retained label.
        let owned_command = item
            .command
            .map(expand);
        let widths = ui
            .formats()
            .widths();
        let mut width = format_width(widths, &owned_name);
        if owned_name.first() == Some(&b'-') {
            width -= 1;
        }
        menu.item_width = menu
            .item_width
            .max(width);
        if width > menu.width {
            menu.width = width;
        }
        menu.push(MenuEntry {
            name: Some(owned_name),
            key: item.key,
            command: owned_command,
        });
    }

    /// Label-fitting phase of `menu_add_item()`, preserving raw bytes and the C narrow-client arithmetic.
    /// Reserves accelerator space only under the upstream quarter-width/full-fit rule.
    ///
    /// # Panics
    /// Panics if the client is no longer registered.
    fn format_item_label(ui: UiBorrow<'_>, client: ClientKey, expanded_name: &[u8], key: Key) -> BString {
        let mut key_name = None;
        let mut trimmed_suffix = None;
        // C's unsigned subtraction made a client narrower than four columns leave
        // the label untrimmed; there is no drawable label area to constrain here.
        let mut max_width = ui
            .clients()
            .with_clients(|clients| {
                clients
                    .client(client)
                    .expect("menu client")
                    .tty()
                    .size()
                    .width
            })
            .wrapping_sub(4);
        let name_length = expanded_name.len();
        if expanded_name.first() != Some(&b'-') && key != Key::UNKNOWN && key != Key::NONE {
            let name = key.name(
                ui.formats()
                    .characters(),
                false,
            );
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
        let mut owned_name = format_trim_right(
            ui.formats()
                .widths(),
            expanded_name,
            max_width,
        );
        if let Some(suffix) = trimmed_suffix {
            owned_name.push(suffix);
        }
        if let Some(key_name) = key_name {
            owned_name.extend_from_slice(b"#[default] #[align=right](");
            owned_name.extend_from_slice(&key_name);
            owned_name.push(b')');
        }
        owned_name
    }
}
bitflags! {
    /// Input and dismissal policies shared by menu creation and key handling.
    /// Mirrors tmux's `MENU_NOMOUSE`, `MENU_TAB` and `MENU_STAYOPEN` flags.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct MenuFlags: u8 {
        const NO_MOUSE = 0x1;
        const TAB = 0x2;
        const STAY_OPEN = 0x4;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Pure input outcome consumed by `menu_key()` after the choice mutation.
/// Choosing requests validation of the current row, not necessarily completion or dismissal.
pub(crate) enum MenuDecision {
    Keep,
    Redraw,
    Choose,
    Close,
}

/// What the caller of `menu_key()` must do next; ui never queues the selected command itself.
#[must_use = "completion must be delivered or queued and a finished menu closed by the caller"]
pub enum MenuKeyOutcome {
    /// The menu stays open without a redraw request.
    Keep,
    /// The menu stays open and its caller must request menu redraw before continuing.
    Redraw,
    /// The menu is finished without a pending selection to deliver.
    Close,
    /// Deliver the selected continuation before closing, with no menu borrow retained.
    Continue {
        continuation: MenuContinuation,
        index: u32,
        key: Key,
    },
    /// C appends the selected command before returning close: queue it first, then close the menu.
    Submit(MenuSubmission),
}

/// Port of `menu_key()`: missing state/choice closes, redraw only schedules menu output,
/// and disabled rows remain open only under STAY_OPEN. Releases UI borrows before
/// returning one-shot completion; a command row without completion is returned for the caller to queue.
pub fn menu_key(ui: UiBorrow<'_>, window: WindowKey, event: MenuKeyInput<'_>) -> MenuKeyOutcome {
    let decision = ui.with_window_ui_mut(window, |ui| {
        let data = ui
            .menu_mut()
            .as_deref_mut()?;
        Some(data.dispatch_key(event))
    });
    let Some(decision) = decision.flatten() else {
        return MenuKeyOutcome::Close;
    };
    match decision {
        MenuDecision::Keep => return MenuKeyOutcome::Keep,
        MenuDecision::Close => return MenuKeyOutcome::Close,
        MenuDecision::Redraw => return MenuKeyOutcome::Redraw,
        MenuDecision::Choose => {}
    }
    let selection = ui.with_window_ui_mut(window, |ui| {
        let data = ui
            .menu_mut()
            .as_deref_mut()?;
        let index = data.choice()?;
        let item = &data
            .menu()
            .item_storage[index];
        if !item.selectable() {
            return Some(Err(!data
                .flags()
                .contains(MenuFlags::STAY_OPEN)));
        }
        let key = item.key;
        let command = item
            .command
            .clone();
        let continuation = data.take_cb();
        let event = data.command_event();
        Some(Ok((continuation, index, key, command, data.fs(), event)))
    });
    let Some(selection) = selection.flatten() else {
        return MenuKeyOutcome::Close;
    };
    let (continuation, index, key, command, target, event) = match selection {
        Ok(selection) => selection,
        Err(true) => return MenuKeyOutcome::Close,
        Err(false) => return MenuKeyOutcome::Keep,
    };
    if let Some(continuation) = continuation {
        return MenuKeyOutcome::Continue {
            continuation,
            index: index as u32,
            key,
        };
    }
    MenuKeyOutcome::Submit(MenuSubmission {
        command: command.expect("selected menu item has a command"),
        target,
        event,
    })
}

/// Placement rule shared by `menu_display()` and `menu_resize()`: keeps a fitting box
/// inside its container, or anchors an oversized box at zero without resizing it.
pub(super) fn menu_clip_position(position: u32, size: u32, container: u32) -> u32 {
    if size >= container {
        return 0;
    }
    position.min(container - size)
}

/// Borrowed `struct menu_item` input consumed synchronously by `Menu::add_item`.
/// An empty name requests a separator; a missing command is distinct from an empty command.
pub struct MenuItemSpec<'a> {
    pub name: &'a [u8],
    pub key: Key,
    pub command: Option<&'a [u8]>,
}

/// Port of `menu_reapply_styles()`: expands normal, selected and border styles for a window target.
/// The target must contain a window key. Valid override text replaces foreground/background only;
/// invalid overrides leave the option style intact. Returns cells without changing menu state,
/// though format expansion and style parsing may access jobs and hyperlink storage.
pub(crate) fn menu_styles(
    ui: UiBorrow<'_>,
    target: &ResolvedTarget,
    overrides: &[Option<BString>; 3],
) -> [Cell; 3] {
    let owner = crate::config::options::OptionOwner::Window(
        target
            .window
            .expect("menu missing window"),
    );
    let mut tree = FormatTree::new_for_keys(
        ui.formats(),
        FormatContext::Jobs,
        None,
        None,
        FormatTag::None,
        FormatFlags::empty(),
    );
    tree.defaults_by_key(None, target.session, target.winlink, target.pane);
    let mut cells = [GRID_DEFAULT_CELL; 3];
    for ((cell, name), override_text) in cells
        .iter_mut()
        .zip([b"menu-style".as_slice(), b"menu-selected-style", b"menu-border-style"])
        .zip(overrides)
    {
        let links = tree.style_links();
        let style = ui
            .formats()
            .options(owner)
            .style(name, links, |text| tree.expand(&text));
        *cell = style
            .unwrap_or_default()
            .cell;
        if let Some(text) = override_text {
            let mut style = Style::from(GRID_DEFAULT_CELL);
            if style
                .parse(
                    ui.formats()
                        .style_links(),
                    *cell,
                    text,
                )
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

/// Menu step of `window_resize()`: clips an installed menu without callbacks or redraw requests.
/// Returns whether a menu exists, including when its position did not change.
pub fn resize_window_menu(ui: UiBorrow<'_>, window: WindowKey, size: Size) -> bool {
    ui.with_window_ui_mut(window, |ui| {
        let Some(menu) = ui
            .menu_mut()
            .as_deref_mut()
        else {
            return false;
        };
        menu.resize(size);
        true
    })
    .unwrap_or(false)
}

/// Data step of `menu_close()`: takes and drops an installed menu, returning whether one was removed.
/// Cancellation runs outside the UI borrow and may remove or replace its owner.
pub fn take_menu(ui: UiBorrow<'_>, window_key: WindowKey) -> bool {
    // Step 1: remove the owner before a cancellation callback can reenter the UI store.
    let menu = ui
        .with_window_ui_mut(window_key, |ui| {
            ui.menu_mut()
                .take()
        })
        .flatten();
    let Some(menu) = menu else { return false };
    // Step 2: the callback may remove the window or replace its menu, outside the borrow.
    drop(menu);
    true
}
/// Input data for installing a menu in its target window.
/// Groups `menu_display()` arguments: borrowed styles/target/event are copied during installation,
/// while the one-shot continuation transfers to the menu owner. A negative starting choice is absent.
pub struct MenuDisplayOptions<'a> {
    pub flags: MenuFlags,
    pub starting_choice: i32,
    pub event: Option<MenuKeyInput<'a>>,
    pub position: Point,
    pub lines: BoxLines,
    pub styles: [Option<&'a [u8]>; 3],
    pub target: Option<&'a ResolvedTarget>,
    pub callback: Option<MenuContinuation>,
}

/// Preparation data step of `menu_display()`: clips placement and initializes the new owner and screen.
/// The resolved window must be live; mouse-disabled menus with a nonnegative starting choice need rows.
pub fn prepare_window_menu(
    ui: UiBorrow<'_>,
    menu: Menu,
    window_key: WindowKey,
    mut options: MenuDisplayOptions<'_>,
) -> Box<MenuState> {
    // Step 1: resolve and clip placement before recording the window's last menu position.
    let mut position = options.position;
    let mut lines = options.lines;
    if lines == BoxLines::BOX_LINES_DEFAULT {
        lines = BoxLines::from_option(
            ui.formats()
                .options(crate::config::options::OptionOwner::Window(window_key))
                .number(b"menu-border-lines"),
        );
    }
    let menu_size = menu.size(lines);
    let size = ui
        .mux()
        .with_registry(|registry| {
            registry
                .window(window_key)
                .expect("menu window")
                .size()
        });
    position.x = menu_clip_position(position.x, menu_size.width, size.width);
    position.y = menu_clip_position(position.y, menu_size.height, size.height);
    let _ = ui.with_window_ui_mut(window_key, |ui| ui.set_menu_last(position));
    options.position = position;
    options.lines = lines;
    // Step 2: prepare the new owner before cancelling the old menu, whose callback may re-enter.
    prepare_menu(ui, menu, window_key, options)
}

/// Installation data step of `menu_display()`: rechecks the window after cancellation may have removed it.
/// Returns `None` and drops the new owner if the window or its UI record no longer exists.
pub fn install_menu(ui: UiBorrow<'_>, window_key: WindowKey, owned_menu: Box<MenuState>) -> Option<()> {
    // Step 1: cancellation may have removed the model while preparing its replacement.
    if !ui
        .mux()
        .with_registry(|registry| {
            registry
                .window(window_key)
                .is_some()
        })
    {
        return None;
    }
    // Step 2: move ownership only when the surviving window still has its UI record.
    let mut owned_menu = Some(owned_menu);
    ui.with_window_ui_mut(window_key, |ui| {
        ui.install_menu(
            owned_menu
                .take()
                .unwrap(),
        );
    })?;
    Some(())
}

/// Owner-preparation phase of `menu_display()`, with border policy and position already resolved.
/// Takes menu/continuation ownership and copies borrowed inputs; no completion runs here.
/// Mouse-disabled menus with a nonnegative starting choice must contain at least one row.
fn prepare_menu(
    ui: UiBorrow<'_>,
    menu: Menu,
    window_key: WindowKey,
    options: MenuDisplayOptions<'_>,
) -> Box<MenuState> {
    let menu_size = menu.size(options.lines);
    let mut owned_menu = Box::new(MenuState::new(
        menu,
        options.flags,
        options.styles,
        options.lines,
        options.position,
        options.callback,
    ));
    if let Some(event) = options.event {
        owned_menu.set_opening_event(event);
    }
    if let Some(target) = options.target {
        owned_menu.set_fs(*target);
    } else {
        let target = ui
            .mux()
            .with_registry(|registry| {
                registry
                    .targets()
                    .window_target(window_key, SessionChoice::MostRecent)
            })
            .unwrap_or(ResolvedTarget::EMPTY);
        owned_menu.set_fs(target);
    }
    owned_menu
        .screen()
        .init(ui.screen_resources(), menu_size.width, menu_size.height, 0);
    let mouse_enabled = !owned_menu
        .flags()
        .contains(MenuFlags::NO_MOUSE);
    if mouse_enabled {
        owned_menu
            .screen()
            .insert_mode(ScreenMode::MOUSE_ALL | ScreenMode::MOUSE_BUTTON);
    }
    owned_menu
        .screen()
        .remove_mode(ScreenMode::CURSOR);
    if !mouse_enabled {
        owned_menu.select_initial(options.starting_choice);
    }
    owned_menu
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::CoreState;
    use crate::client::KeyEvent;
    use crate::command::queue::queues::CommandQueues;
    use crate::server::window_menu::{close_menu as menu_close, display_menu as menu_display};
    use crate::ui::overlay::probe;
    use bstr::BString;
    use std::rc::Rc;
    use std::sync::Arc;

    mod border_choices {
        use super::*;
        use crate::emulator::screen_write::BorderCellType;
        use crate::emulator::test_support::screen_write::ScreenOptions;
        use crate::kernel::attributes::CellAttributes;
        use crate::text::utf8::Utf8Char;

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

        /// Given each border style, when a menu redraws, then its bottom edge keeps the drawn bytes.
        #[test]
        fn menu_redraw_keeps_every_border_style() {
            let options = ScreenOptions::install();
            let core = options.core();
            let ui = core.ui_borrow();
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
                let mut state = MenuState::new(
                    Menu::new(
                        core.mux_borrow()
                            .widths(),
                        b" ",
                    ),
                    MenuFlags::empty(),
                    [None; 3],
                    lines,
                    Point::default(),
                    None,
                );
                state
                    .screen()
                    .init(ui.screen_resources(), 5, 2, 0);
                ui.with_writer(|borrow| {
                    state.update(
                        borrow,
                        &crate::format::FormatDrawInputs {
                            style_links: core
                                .format_borrow()
                                .style_links(),
                            screen_resources: ui.screen_resources(),
                        },
                        [Cell::default(); 3],
                    )
                });
                let mut drawn = Vec::new();
                for column in 0..5 {
                    let cell = state
                        .screen()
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
        use crate::emulator::test_support::input::PaneFixture;

        /// Given an installed menu, when keys keep, redraw or select it, then only dismissal reports close.
        #[test]
        fn navigation_keeps_the_menu_and_selection_runs_the_callback_once() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let (client, window) = core
                .client_borrow()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client_keys()[0];
                    let window = clients
                        .client_current_window(models, client)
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
                core.server_borrow(),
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
                    callback: Some(probe::completion(move |server, index, key| {
                        assert!(server.is_some());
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
                let outcome = menu_key(
                    core.ui_borrow(),
                    window,
                    MenuKeyInput {
                        key: event.key,
                        mouse: &event.m,
                    },
                );
                assert!(!selected.get(), "UI must return completion without delivering it");
                let outcome = deliver_selection(core, outcome);
                assert_eq!(matches!(outcome, MenuKeyOutcome::Close), close);
            }
            assert!(selected.get(), "selection callback was not delivered");
            menu_close(core.server_borrow(), window);
            let event = KeyEvent::default();
            assert!(matches!(
                menu_key(
                    core.ui_borrow(),
                    window,
                    MenuKeyInput {
                        key: event.key,
                        mouse: &event.m
                    }
                ),
                MenuKeyOutcome::Close
            ));
        }
    }

    mod display {
        use super::*;
        use crate::client::test_support::register_test_client;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::server::ServerActions;

        #[test]
        fn borderless_size_ignores_the_title_and_drives_placement_cursor_and_resize() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let (client, window) = core
                .client_borrow()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client_keys()[0];
                    let window = clients
                        .client_current_window(models, client)
                        .unwrap()
                        .key()
                        .unwrap();
                    (client, window)
                });
            core.mux_borrow()
                .with_registry_mut(|models| {
                    models
                        .window_mut(window)
                        .unwrap()
                        .options_mut()
                        .set_number(b"menu-border-lines", 6);
                });
            for lines in [BoxLines::BOX_LINES_NONE, BoxLines::BOX_LINES_DEFAULT, BoxLines::BOX_LINES_SINGLE] {
                let mut menu = Menu::new(
                    core.mux_borrow()
                        .widths(),
                    b"This title must not reserve width",
                );
                for name in [b"one".as_slice(), b"", b"-disabled", b"four"] {
                    menu.add_item(
                        core.ui_borrow(),
                        MenuItemSpec {
                            name,
                            key: Key::NONE,
                            command: None,
                        },
                        None,
                        client,
                        None,
                    );
                }
                assert_eq!(
                    menu.size(BoxLines::BOX_LINES_NONE),
                    Size {
                        width: 10,
                        height: 4
                    }
                );
                assert_eq!(
                    menu.size(BoxLines::BOX_LINES_SINGLE),
                    Size {
                        width: 37,
                        height: 6
                    }
                );
                assert_eq!(
                    menu_display(
                        core.server_borrow(),
                        menu,
                        client,
                        MenuDisplayOptions {
                            flags: MenuFlags::NO_MOUSE,
                            starting_choice: 0,
                            event: None,
                            position: Point {
                                x: 99,
                                y: 99
                            },
                            lines,
                            styles: [None; 3],
                            target: None,
                            callback: None,
                        }
                    ),
                    Some(())
                );
                core.ui_borrow()
                    .with_window_ui_mut(window, |ui| {
                        let state = ui
                            .menu_mut()
                            .as_deref_mut()
                            .unwrap();
                        let borderless = lines != BoxLines::BOX_LINES_SINGLE;
                        let expected_size = if borderless {
                            Size {
                                width: 10,
                                height: 4,
                            }
                        } else {
                            Size {
                                width: 37,
                                height: 6,
                            }
                        };
                        assert_eq!(
                            state
                                .area()
                                .size,
                            expected_size
                        );
                        assert_eq!(
                            (
                                state
                                    .screen()
                                    .grid()
                                    .width(),
                                state
                                    .screen()
                                    .grid()
                                    .height()
                            ),
                            (expected_size.width, expected_size.height)
                        );
                        assert_eq!(
                            state
                                .area()
                                .origin,
                            if borderless {
                                Point {
                                    x: 10,
                                    y: 1,
                                }
                            } else {
                                Point::default()
                            }
                        );
                        assert_eq!(
                            state.cursor(),
                            if borderless {
                                Point {
                                    x: 11,
                                    y: 1,
                                }
                            } else {
                                Point {
                                    x: 2,
                                    y: 1,
                                }
                            }
                        );
                        state.select_initial(3);
                        assert_eq!(
                            state
                                .cursor()
                                .y,
                            4
                        );
                        state.select_initial(-1);
                        assert_eq!(
                            state
                                .cursor()
                                .y,
                            state
                                .area()
                                .origin
                                .y
                        );
                        state.resize(Size {
                            width: 9,
                            height: 3,
                        });
                        assert_eq!(
                            state
                                .area()
                                .origin,
                            Point::default()
                        );
                        assert_eq!(
                            state
                                .area()
                                .size,
                            expected_size
                        );
                    })
                    .unwrap();
            }
            menu_close(core.server_borrow(), window);
        }

        /// Given no current window, when a menu is displayed, then installation fails without creating state.
        #[test]
        fn missing_window_does_not_install_a_menu() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = register_test_client(&core, b"menu-missing");
            // When
            let result = menu_display(
                core.server_borrow(),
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

        #[test]
        fn replacing_a_menu_can_destroy_its_window_from_the_cancel_callback_without_repeating_completion() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let (client, window) = core
                .client_borrow()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client_keys()[0];
                    let window = clients
                        .client_current_window(models, client)
                        .unwrap()
                        .key()
                        .unwrap();
                    (client, window)
                });
            let log = Rc::new(std::cell::RefCell::new(Vec::new()));
            let first_log = Rc::clone(&log);
            let first_root = Arc::downgrade(&core.shared_state());
            assert_eq!(
                display_menu_with_callback(
                    core.server_borrow(),
                    client,
                    Box::new(move |supplied_core, index, key| {
                        assert!(supplied_core.is_none());
                        assert_eq!((index, key), (u32::MAX, Key::NONE));
                        first_log
                            .borrow_mut()
                            .push("first-cancel");
                        let core = first_root
                            .upgrade()
                            .unwrap();
                        menu_close(core.server_borrow(), window);
                        ServerActions::new(core.server_borrow()).kill_window(window, false);
                        core.mux_borrow()
                            .with_registry(|registry| {
                                assert!(
                                    registry
                                        .window(window)
                                        .is_none()
                                );
                                assert!(
                                    registry
                                        .window_storage(window)
                                        .unwrap()
                                        .destroyed()
                                );
                            });
                        first_log
                            .borrow_mut()
                            .push("destroy-returned");
                    })
                ),
                Some(())
            );
            assert!(
                log.borrow()
                    .is_empty()
            );
            let second_log = Rc::clone(&log);
            let second_root = Arc::downgrade(&core.shared_state());

            let installed = display_menu_with_callback(
                core.server_borrow(),
                client,
                Box::new(move |supplied_core, index, key| {
                    assert!(supplied_core.is_none());
                    assert_eq!((index, key), (u32::MAX, Key::NONE));
                    let core = second_root
                        .upgrade()
                        .unwrap();
                    core.mux_borrow()
                        .with_registry(|registry| {
                            assert!(
                                registry
                                    .window(window)
                                    .is_none()
                            )
                        });
                    second_log
                        .borrow_mut()
                        .push("second-cancel");
                }),
            );

            assert_eq!(installed, None, "replacement must not revive the destroyed window");
            assert_eq!(*log.borrow(), ["first-cancel", "destroy-returned", "second-cancel"]);
            menu_close(core.server_borrow(), window);
            drop(fixture);
            assert_eq!(*log.borrow(), ["first-cancel", "destroy-returned", "second-cancel"]);
        }

        /// Given an attached client, when mouse input is disabled, then installation selects the next usable row.
        #[test]
        fn mouse_flags_control_initial_selection_and_screen_mode() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let (client, window) = core
                .client_borrow()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client_keys()[0];
                    (
                        client,
                        clients
                            .client_current_window(models, client)
                            .unwrap()
                            .key()
                            .unwrap(),
                    )
                });
            for (flags, expected) in [(MenuFlags::empty(), None), (MenuFlags::NO_MOUSE, Some(3))] {
                // When
                let result = menu_display(
                    core.server_borrow(),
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
                core.ui_borrow()
                    .with_window_ui_mut(window, |ui| {
                        let menu = ui
                            .menu_mut()
                            .as_deref_mut()
                            .unwrap();
                        assert_eq!(menu.choice(), expected);
                        assert_eq!(
                            menu.screen()
                                .mode()
                                .contains(ScreenMode::MOUSE_ALL),
                            flags.is_empty()
                        );
                        assert_eq!(
                            menu.area()
                                .origin,
                            Point {
                                x: 10,
                                y: 0
                            }
                        );
                    })
                    .unwrap();
            }
            menu_close(core.server_borrow(), window);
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
            assert_eq!(
                menu.key(
                    &mut None,
                    MenuFlags::empty(),
                    0,
                    0,
                    BoxLines::BOX_LINES_SINGLE,
                    MenuKeyInput {
                        key: event.key,
                        mouse: &event.m
                    }
                ),
                MenuDecision::Close
            );
            assert_eq!(
                menu.key(
                    &mut None,
                    MenuFlags::STAY_OPEN,
                    0,
                    0,
                    BoxLines::BOX_LINES_SINGLE,
                    MenuKeyInput {
                        key: event.key,
                        mouse: &event.m
                    }
                ),
                MenuDecision::Keep
            );
            assert_eq!(
                menu.key(
                    &mut None,
                    MenuFlags::NO_MOUSE,
                    0,
                    0,
                    BoxLines::BOX_LINES_SINGLE,
                    MenuKeyInput {
                        key: event.key,
                        mouse: &event.m
                    }
                ),
                MenuDecision::Close
            );
        }
    }

    mod commands {
        use super::*;
        use crate::client::test_support::register_test_client;

        /// Given absent, empty and byte commands, when added, then expansion preserves their distinct values.
        #[test]
        fn expansion_keeps_absent_empty_and_non_utf8_commands_distinct() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = register_test_client(&core, b"menu-client");
            let mut menu = Menu::new(
                core.mux_borrow()
                    .widths(),
                b"menu",
            );
            let commands = [None, Some(b"".as_slice()), Some(b"#{client_name}-\xff".as_slice())];

            // When
            for command in commands {
                menu.add_item(
                    core.ui_borrow(),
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
        use crate::emulator::test_support::input::PaneFixture;

        /// Given a styled title, when an empty menu is created, then style markers do not contribute to width.
        #[test]
        fn an_empty_menu_takes_its_width_from_the_title() {
            // Given
            let utf8 = WidthTable::default();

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
            let mut menu = Menu::new(&WidthTable::default(), b"menu-\xff");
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
            let menu = Menu::new(&WidthTable::default(), &title);
            title.fill(b'x');
            // Then
            assert_eq!(
                menu.title_bytes
                    .as_slice(),
                b"menu-\xff"
            );
        }

        /// Replacement cancels the first owner once; closing cancels only the second owner, once.
        #[test]
        fn teardown_delivers_the_cancel_key_once() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let (client, window) = core
                .client_borrow()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client_keys()[0];
                    let window = clients
                        .client_current_window(models, client)
                        .unwrap()
                        .key()
                        .unwrap();
                    (client, window)
                });
            let calls = Rc::new(std::cell::RefCell::new(Vec::new()));
            for owner in ["first", "second"] {
                let observed = Rc::clone(&calls);
                assert_eq!(
                    display_menu_with_callback(
                        core.server_borrow(),
                        client,
                        Box::new(move |supplied_server, index, key| {
                            assert!(supplied_server.is_none());
                            observed
                                .borrow_mut()
                                .push((owner, index, key));
                        })
                    ),
                    Some(())
                );
                let expected = if owner == "first" {
                    Vec::new()
                } else {
                    vec![("first", u32::MAX, Key::NONE)]
                };
                assert_eq!(*calls.borrow(), expected);
            }

            menu_close(core.server_borrow(), window);
            assert_eq!(*calls.borrow(), [("first", u32::MAX, Key::NONE), ("second", u32::MAX, Key::NONE)]);
            menu_close(core.server_borrow(), window);
            drop(fixture);
            assert_eq!(*calls.borrow(), [("first", u32::MAX, Key::NONE), ("second", u32::MAX, Key::NONE)]);
        }
    }

    fn display_menu_with_callback(
        server: crate::server::ServerBorrow<'_>,
        client: ClientKey,
        callback: Box<probe::CompletionObserver>,
    ) -> Option<()> {
        menu_display(
            server,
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
                callback: Some(probe::completion(callback)),
            },
        )
    }

    fn deliver_selection(core: &CoreState, outcome: MenuKeyOutcome) -> MenuKeyOutcome {
        match outcome {
            MenuKeyOutcome::Continue {
                continuation,
                index,
                key,
            } => {
                crate::command::interaction::key_dispatch::continue_menu(
                    core.command_borrow(),
                    continuation,
                    index,
                    key,
                );
                MenuKeyOutcome::Close
            }
            outcome => outcome,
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
            item_width: 6,
            title_bytes: BString::default(),
            item_storage: Vec::new(),
        };
        for name in [Some(b"one".as_slice()), None, Some(b"-disabled".as_slice()), Some(b"four".as_slice())] {
            menu.push(entry(name));
        }
        menu
    }

    /// C menu.c:265–271 delivers cancellation once before releasing the menu screen's resources.
    #[test]
    fn cancellation_reenters_before_the_screen_resources_are_released() {
        use crate::emulator::hyperlinks::{HyperlinkStore, Hyperlinks};
        use crate::emulator::test_support::input::PaneFixture;
        use std::cell::{Cell, RefCell};

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let (client, window) = core
            .client_borrow()
            .with_registry_and_clients(|models, clients| {
                let client = clients.client_keys()[0];
                (
                    client,
                    clients
                        .client_current_window(models, client)
                        .unwrap()
                        .key()
                        .unwrap(),
                )
            });
        let store = Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(
            core.mux_borrow()
                .widths(),
        ))));
        let screen_lifetime = Rc::downgrade(&store);
        let during_cancel = screen_lifetime.clone();
        let calls = Rc::new(Cell::new(0));
        let observed = Rc::clone(&calls);
        let cleanup = Arc::downgrade(&core.shared_state());
        assert_eq!(
            display_menu_with_callback(
                core.server_borrow(),
                client,
                Box::new(move |supplied, index, key| {
                    assert!(supplied.is_none());
                    assert_eq!((index, key), (u32::MAX, Key::NONE));
                    assert!(
                        during_cancel
                            .upgrade()
                            .is_some(),
                        "cancel must precede screen free"
                    );
                    let core = cleanup
                        .upgrade()
                        .unwrap();
                    core.ui_borrow()
                        .with_window_ui_mut(window, |ui| {
                            assert!(
                                ui.menu_mut()
                                    .is_none()
                            )
                        });
                    menu_close(core.server_borrow(), window);
                    observed.set(observed.get() + 1);
                })
            ),
            Some(())
        );
        // A private hyperlink store makes the screen's existing resource ownership observable without a hook.
        core.ui_borrow()
            .with_window_ui_mut(window, |ui| {
                ui.menu_mut()
                    .as_mut()
                    .unwrap()
                    .screen()
                    .set_hyperlinks(Some(Hyperlinks::new(store)));
            });
        menu_close(core.server_borrow(), window);
        assert_eq!(calls.get(), 1);
        assert!(
            screen_lifetime
                .upgrade()
                .is_none()
        );
        menu_close(core.server_borrow(), window);
        assert_eq!(calls.get(), 1);
    }

    /// C menu.c:553–562 enqueues selection before returning close; here the caller queues the returned
    /// submission, so selection must leave the menu installed and the queue untouched.
    #[test]
    fn selected_commands_are_submitted_while_the_menu_is_still_installed() {
        use crate::app::driver::{RoleDriver, run_role};
        use crate::client::test_support::{register_test_client_with_session, session};
        use crate::command::queue::cmdq_next;

        run_role(|| async {
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let session = session(&core, b"menu-queue");
            crate::command::test_support::link_window(&core, session, 0, b"menu-queue");
            let client = register_test_client_with_session(&core, b"menu-queue", session);
            let mut driver = RoleDriver::start(owner).unwrap();
            let mut menu = Menu::new(
                core.mux_borrow()
                    .widths(),
                b"queue",
            );
            menu.push(MenuEntry {
                name: Some(BString::from("choose")),
                key: Key::NONE,
                command: Some(BString::from("set-buffer -b menu-queue accepted")),
            });
            let window = core
                .client_borrow()
                .with_registry_and_clients(|models, clients| {
                    clients
                        .client_current_window(models, client)
                        .unwrap()
                        .key()
                        .unwrap()
                });
            assert_eq!(
                menu_display(
                    core.server_borrow(),
                    menu,
                    client,
                    MenuDisplayOptions {
                        flags: MenuFlags::NO_MOUSE,
                        starting_choice: 0,
                        event: None,
                        position: Point::default(),
                        lines: BoxLines::BOX_LINES_SINGLE,
                        styles: [None; 3],
                        target: None,
                        callback: None,
                    }
                ),
                Some(())
            );
            let outcome = menu_key(
                core.ui_borrow(),
                window,
                MenuKeyInput {
                    key: Key::from_char('\r'),
                    mouse: &MouseEvent::default(),
                },
            );
            let MenuKeyOutcome::Submit(submission) = outcome else {
                panic!("a command row without completion must be submitted");
            };
            assert_eq!(submission.command, "set-buffer -b menu-queue accepted");
            assert!(
                submission
                    .event
                    .is_none()
            );
            core.ui_borrow()
                .with_window_ui_mut(window, |ui| {
                    assert!(
                        ui.menu_mut()
                            .is_some()
                    )
                });
            assert_eq!(
                cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                0,
                "ui must not queue the command"
            );
            let buffers = core
                .format_borrow()
                .buffers();
            assert!(
                buffers
                    .get(b"menu-queue")
                    .is_none()
            );
            menu_close(core.server_borrow(), window);
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn navigation_skips_disabled_entries_and_keeps_tab_close_timing() {
        let menu = menu_fixture();
        let mut choice = None;
        let mut event = KeyEvent {
            key: Key::DOWN,
            ..KeyEvent::default()
        };
        assert_eq!(
            menu.key(
                &mut choice,
                MenuFlags::empty(),
                0,
                0,
                BoxLines::BOX_LINES_SINGLE,
                MenuKeyInput {
                    key: event.key,
                    mouse: &event.m
                }
            ),
            MenuDecision::Redraw
        );
        assert_eq!(choice, Some(0));
        assert_eq!(
            menu.key(
                &mut choice,
                MenuFlags::empty(),
                0,
                0,
                BoxLines::BOX_LINES_SINGLE,
                MenuKeyInput {
                    key: event.key,
                    mouse: &event.m
                }
            ),
            MenuDecision::Redraw
        );
        assert_eq!(choice, Some(3));
        event.key = Key::from_char('\t');
        assert_eq!(
            menu.key(
                &mut choice,
                MenuFlags::TAB,
                0,
                0,
                BoxLines::BOX_LINES_SINGLE,
                MenuKeyInput {
                    key: event.key,
                    mouse: &event.m
                }
            ),
            MenuDecision::Close
        );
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
        assert_eq!(
            menu.key(
                &mut choice,
                MenuFlags::empty(),
                4,
                5,
                BoxLines::BOX_LINES_SINGLE,
                MenuKeyInput {
                    key: event.key,
                    mouse: &event.m
                }
            ),
            MenuDecision::Redraw
        );
        assert_eq!(choice, Some(0));
        event
            .m
            .y = 9;
        event
            .m
            .button = 3;
        assert_eq!(
            menu.key(
                &mut choice,
                MenuFlags::empty(),
                4,
                5,
                BoxLines::BOX_LINES_SINGLE,
                MenuKeyInput {
                    key: event.key,
                    mouse: &event.m
                }
            ),
            MenuDecision::Choose
        );
        assert_eq!(choice, Some(0));
        event
            .m
            .x = 15;
        assert_eq!(
            menu.key(
                &mut choice,
                MenuFlags::empty(),
                4,
                5,
                BoxLines::BOX_LINES_SINGLE,
                MenuKeyInput {
                    key: event.key,
                    mouse: &event.m
                }
            ),
            MenuDecision::Close
        );
        event
            .m
            .button = mouse_button::DRAG | 3;
        assert_eq!(
            menu.key(
                &mut choice,
                MenuFlags::empty(),
                4,
                5,
                BoxLines::BOX_LINES_SINGLE,
                MenuKeyInput {
                    key: event.key,
                    mouse: &event.m
                }
            ),
            MenuDecision::Redraw
        );
        assert_eq!(choice, None);
    }

    #[test]
    fn borderless_mouse_hits_first_and_last_rows_but_not_the_right_or_bottom_edge() {
        let menu = menu_fixture();
        let mut choice = None;
        for (x, y, expected) in [(4, 5, Some(0)), (11, 8, Some(3)), (12, 8, None), (4, 9, None)] {
            let event = KeyEvent {
                key: Key::MOUSE,
                m: MouseEvent {
                    x,
                    y,
                    button: mouse_button::DRAG | 3,
                    ..MouseEvent::default()
                },
                ..KeyEvent::default()
            };
            menu.key(
                &mut choice,
                MenuFlags::empty(),
                4,
                5,
                BoxLines::BOX_LINES_NONE,
                MenuKeyInput {
                    key: event.key,
                    mouse: &event.m,
                },
            );
            assert_eq!(choice, expected, "({x}, {y})");
        }
    }

    /// Given mouse policies and boundary hits, when input is decided, then only highlight updates the row.
    #[test]
    fn mouse_policies_preserve_selection_order_and_exclusive_hit_boundaries() {
        use MenuDecision::{Choose, Close, Keep, Redraw};

        let menu = menu_fixture();
        let motion = mouse_button::DRAG | 3;
        for (flags, button, x, y, old, expected, next) in [
            (MenuFlags::empty(), motion, 13, 9, None, Redraw, Some(3)),
            (MenuFlags::empty(), motion, 13, 9, Some(3), Keep, Some(3)),
            (MenuFlags::empty(), motion, 14, 9, Some(3), Redraw, None),
            (MenuFlags::empty(), motion, 3, 6, None, Keep, None),
            (MenuFlags::empty(), motion, 4, 5, Some(0), Redraw, None),
            (MenuFlags::empty(), motion, 4, 10, Some(0), Redraw, None),
            (MenuFlags::empty(), 3, 13, 9, Some(0), Choose, Some(0)),
            (MenuFlags::empty(), 3, 14, 9, Some(0), Close, Some(0)),
            (MenuFlags::NO_MOUSE, mouse_button::LEFT, 99, 99, Some(3), Keep, Some(3)),
            (MenuFlags::NO_MOUSE, mouse_button::WHEEL_UP, 4, 6, Some(3), Close, Some(3)),
            (MenuFlags::STAY_OPEN, mouse_button::LEFT, 13, 9, Some(0), Choose, Some(0)),
            (MenuFlags::STAY_OPEN, mouse_button::LEFT, 14, 9, Some(0), Close, Some(0)),
            (MenuFlags::STAY_OPEN, 3, 14, 9, Some(0), Redraw, None),
            (MenuFlags::STAY_OPEN, 3, 14, 9, None, Keep, None),
            (MenuFlags::STAY_OPEN, mouse_button::DRAG, 13, 9, Some(0), Redraw, Some(3)),
            (MenuFlags::STAY_OPEN, mouse_button::WHEEL_DOWN, 13, 9, Some(0), Redraw, Some(3)),
            (MenuFlags::TAB, 3, 13, 9, Some(0), Choose, Some(0)),
        ] {
            let event = KeyEvent {
                key: Key::MOUSE,
                m: MouseEvent {
                    x,
                    y,
                    button,
                    ..MouseEvent::default()
                },
                ..KeyEvent::default()
            };
            let mut choice = old;
            assert_eq!(
                menu.key(
                    &mut choice,
                    flags,
                    4,
                    5,
                    BoxLines::BOX_LINES_SINGLE,
                    MenuKeyInput {
                        key: event.key,
                        mouse: &event.m
                    }
                ),
                expected,
                "{flags:?}, {event:?}"
            );
            assert_eq!(choice, next, "{flags:?}, {event:?}");
        }
    }

    /// Given a dismissal key used as an accelerator, when pressed, then the enabled row wins first.
    #[test]
    fn accelerators_precede_navigation_and_dismissal() {
        let mut menu = menu_fixture();
        menu.item_storage[2].key = Key::from_char('q');
        let event = KeyEvent {
            key: Key::from_char('q'),
            ..KeyEvent::default()
        };
        let mut choice = Some(0);
        assert_eq!(
            menu.key(
                &mut choice,
                MenuFlags::empty(),
                0,
                0,
                BoxLines::BOX_LINES_SINGLE,
                MenuKeyInput {
                    key: event.key,
                    mouse: &event.m
                }
            ),
            MenuDecision::Close
        );
        menu.item_storage[3].key = event.key;
        assert_eq!(
            menu.key(
                &mut choice,
                MenuFlags::empty(),
                0,
                0,
                BoxLines::BOX_LINES_SINGLE,
                MenuKeyInput {
                    key: event.key,
                    mouse: &event.m
                }
            ),
            MenuDecision::Choose
        );
        assert_eq!(choice, Some(3));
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

    #[test]
    fn queued_selection_uses_the_saved_synthetic_event_not_the_triggering_input() {
        use crate::app::driver::{RoleDriver, run_role};
        use crate::client::test_support::{register_test_client_with_session, session};
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::link_window;

        run_role(|| async {
            let owner = crate::app::core::test_support::test_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            let mut driver = RoleDriver::start(owner).unwrap();
            let session = session(core, b"menu-event");
            link_window(core, session, 0, b"menu-event");
            let client = register_test_client_with_session(core, b"menu-event", session);
            let window = core
                .client_borrow()
                .with_registry_and_clients(|models, clients| {
                    clients
                        .client_current_window(models, client)
                        .unwrap()
                        .key()
                        .unwrap()
                });
            let mouse = MouseEvent {
                valid: true,
                x: 7,
                y: 8,
                button: mouse_button::RIGHT,
                ..MouseEvent::default()
            };
            let trigger = KeyEvent {
                client: Some(client),
                key: Key::from_char('\r'),
                m: MouseEvent {
                    x: 91,
                    y: 92,
                    ..mouse
                },
                bytes: Rc::from(b"trigger-input".as_slice()),
            };
            for mut opening in [
                None,
                Some(KeyEvent {
                    client: Some(client),
                    key: Key::from_char('m'),
                    m: mouse,
                    bytes: Rc::from(b"opening-input".as_slice()),
                }),
                Some(KeyEvent {
                    m: mouse,
                    ..KeyEvent::default()
                }),
            ] {
                let trace = std::cell::RefCell::new(Vec::new());
                let expected = match opening.as_ref() {
                    Some(event) if event.key != Key::NONE => KeyEvent {
                        key: event.key,
                        m: event.m,
                        ..KeyEvent::default()
                    },
                    _ => KeyEvent::default(),
                };
                let mut menu = Menu::new(
                    core.mux_borrow()
                        .widths(),
                    b"event",
                );
                menu.push(MenuEntry {
                    name: Some(BString::from("choose")),
                    key: Key::NONE,
                    command: Some(BString::from("wait-for menu-event-trace")),
                });
                assert_eq!(
                    menu_display(
                        core.server_borrow(),
                        menu,
                        client,
                        MenuDisplayOptions {
                            flags: MenuFlags::NO_MOUSE,
                            starting_choice: 0,
                            event: opening
                                .as_ref()
                                .map(|event| MenuKeyInput {
                                    key: event.key,
                                    mouse: &event.m
                                }),
                            position: Point::default(),
                            lines: BoxLines::BOX_LINES_SINGLE,
                            styles: [None; 3],
                            target: None,
                            callback: None,
                        },
                    ),
                    Some(())
                );
                trace
                    .borrow_mut()
                    .push("installed");
                if let Some(event) = opening.as_mut() {
                    assert_eq!(Rc::strong_count(&event.bytes), 1, "menu retains no opening byte owner");
                    event.key = Key::from_char('x');
                    event
                        .m
                        .x = 99;
                }

                let outcome = menu_key(
                    core.ui_borrow(),
                    window,
                    MenuKeyInput {
                        key: trigger.key,
                        mouse: &trigger.m,
                    },
                );
                let MenuKeyOutcome::Submit(submission) = outcome else {
                    panic!("a command row without completion must be submitted");
                };
                trace
                    .borrow_mut()
                    .push("selected");
                // Act as the key dispatcher: queue the submission, then close.
                CommandQueues::new(core.command_borrow()).queue_menu_command(
                    client,
                    &submission.command,
                    submission.target,
                    submission.event,
                );
                menu_close(core.server_borrow(), window);
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                // Wake the real command so its still-current item can be observed without a new queue port.
                crate::command::wait::WaitChannels::new(core.command_borrow()).signal(b"menu-event-trace");
                let store = core
                    .client_borrow()
                    .queue();
                let item = store
                    .running(crate::queue::QueueOwner::Client(client))
                    .expect("selected command waited on its channel");
                let saved = store.with_item(item, |item| {
                    item.state()
                        .event()
                        .clone()
                });
                assert_eq!(saved, expected);
                assert_ne!(saved, trigger);
                assert!(
                    saved
                        .client
                        .is_none()
                );
                assert!(
                    saved
                        .bytes
                        .is_empty()
                );
                assert!(!Rc::ptr_eq(&saved.bytes, &trigger.bytes));
                trace
                    .borrow_mut()
                    .push("saved-event-observed");
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                trace
                    .borrow_mut()
                    .push("drained");
                assert_eq!(*trace.borrow(), ["installed", "selected", "saved-event-observed", "drained"]);
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn selection_reentry_replacement_is_cancelled_once_when_the_caller_closes() {
        use crate::emulator::test_support::input::PaneFixture;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let (client, window) = core
            .client_borrow()
            .with_registry_and_clients(|models, clients| {
                let client = clients.client_keys()[0];
                let window = clients
                    .client_current_window(models, client)
                    .unwrap()
                    .key()
                    .unwrap();
                (client, window)
            });
        let trace = Rc::new(std::cell::RefCell::new(Vec::new()));
        let selection_trace = Rc::clone(&trace);
        let replacement_root = Arc::downgrade(&core.shared_state());
        assert_eq!(
            display_menu_with_callback(
                core.server_borrow(),
                client,
                Box::new(move |supplied_core, index, key| {
                    let core = supplied_core.expect("selection supplies its core");
                    assert_eq!((index, key), (0, Key::NONE));
                    selection_trace
                        .borrow_mut()
                        .push("selected");
                    core.ui()
                        .with_window_ui_mut(window, |ui| {
                            assert!(
                                ui.menu_mut()
                                    .as_deref_mut()
                                    .unwrap()
                                    .take_cb()
                                    .is_none(),
                                "completion was taken before reentry"
                            );
                        })
                        .unwrap();
                    let cancellation_trace = Rc::clone(&selection_trace);
                    assert_eq!(
                        display_menu_with_callback(
                            core,
                            client,
                            Box::new(move |supplied_core, index, key| {
                                assert!(supplied_core.is_none());
                                assert_eq!((index, key), (u32::MAX, Key::NONE));
                                let core = replacement_root
                                    .upgrade()
                                    .unwrap();
                                core.ui_borrow()
                                    .with_window_ui_mut(window, |ui| {
                                        assert!(
                                            ui.menu_mut()
                                                .is_none()
                                        )
                                    })
                                    .unwrap();
                                menu_close(core.server_borrow(), window);
                                cancellation_trace
                                    .borrow_mut()
                                    .push("replacement-cancel");
                            }),
                        ),
                        Some(())
                    );
                    selection_trace
                        .borrow_mut()
                        .push("replacement-installed");
                }),
            ),
            Some(())
        );
        let mut event = KeyEvent {
            key: Key::DOWN,
            ..KeyEvent::default()
        };
        assert!(matches!(
            menu_key(
                core.ui_borrow(),
                window,
                MenuKeyInput {
                    key: event.key,
                    mouse: &event.m
                }
            ),
            MenuKeyOutcome::Redraw
        ));
        event.key = Key::from_char('\r');

        let outcome = menu_key(
            core.ui_borrow(),
            window,
            MenuKeyInput {
                key: event.key,
                mouse: &event.m,
            },
        );
        assert!(
            trace
                .borrow()
                .is_empty(),
            "UI must not run the selection"
        );
        assert!(matches!(deliver_selection(core, outcome), MenuKeyOutcome::Close));
        trace
            .borrow_mut()
            .push("selection-returned");
        assert_eq!(*trace.borrow(), ["selected", "replacement-installed", "selection-returned"]);
        // Match handle_menu_key's existing unconditional close, rather than preserving the replacement.
        menu_close(core.server_borrow(), window);
        trace
            .borrow_mut()
            .push("caller-close-returned");
        menu_close(core.server_borrow(), window);
        assert!(matches!(
            menu_key(
                core.ui_borrow(),
                window,
                MenuKeyInput {
                    key: event.key,
                    mouse: &event.m
                }
            ),
            MenuKeyOutcome::Close
        ));
        drop(fixture);

        assert_eq!(
            *trace.borrow(),
            [
                "selected",
                "replacement-installed",
                "selection-returned",
                "replacement-cancel",
                "caller-close-returned"
            ]
        );
    }
}

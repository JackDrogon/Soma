use super::menu::{Menu, MenuDecision, MenuFlags, MenuKeyInput, menu_clip_position};
use super::menu_commands::MenuCommandEvent;
use super::menu_draw::{MenuDrawStyle, draw_menu};
use crate::emulator::screen::Screen;
use crate::emulator::screen_write::ScreenWriter;
use crate::emulator::writer_borrow::WriterBorrow;
use crate::format::FormatDrawInputs;
use crate::format::box_drawing::BoxDrawing;
use crate::kernel::border::BoxLines;
use crate::kernel::cell::Cell;
use crate::kernel::colour::Colour;
use crate::kernel::geometry::{Point, Rect, Size};
use crate::kernel::key::Key;
use crate::kernel::model_key::ClientKey;
use crate::kernel::mouse::MouseEvent;
use crate::kernel::target::ResolvedTarget;
use crate::ui::mode::list::mode_tree::WeakModeTree;
use bstr::BString;

/// One-shot menu completion data, interpreted at the command input boundary.
pub enum MenuContinuation {
    TreeMenu {
        tree: WeakModeTree,
        client: Option<ClientKey>,
        line: u32,
    },
    #[allow(dead_code, reason = "the probe payload is deliberately uninhabited outside tests")]
    Probe(probe::MenuProbe),
}

impl MenuContinuation {
    /// Tree menus ignore cancellation; test observers retain the original cancellation arguments.
    pub(crate) fn cancel(self) {
        match self {
            Self::TreeMenu {
                ..
            } => {}
            Self::Probe(probe) => probe::cancel(probe),
        }
    }
}

/// Installed window overlay, mirroring `struct menu_data`.
/// Owns its menu, drawing screen and pending completion; `choice` is absent or a
/// stored row index, which may refer to a separator or disabled row during navigation.
pub struct MenuState {
    flags: MenuFlags,
    style: Option<BString>,
    border_style: Option<BString>,
    selected_style: Option<BString>,
    style_gc: Cell,
    border_style_gc: Cell,
    selected_style_gc: Cell,
    border_lines: BoxLines,
    fs: ResolvedTarget,
    key: Key,
    m: MouseEvent,
    s: Screen,
    px: u32,
    py: u32,
    menu: Box<Menu>,
    choice: Option<usize>,
    cb: Option<MenuContinuation>,
}

impl MenuState {
    /// Owns a prepared menu and copies its style overrides before installation.
    pub(crate) fn new(
        menu: Menu,
        flags: MenuFlags,
        styles: [Option<&[u8]>; 3],
        lines: BoxLines,
        position: Point,
        callback: Option<MenuContinuation>,
    ) -> Self {
        Self {
            flags,
            style: styles[0].map(BString::from),
            border_style: styles[2].map(BString::from),
            selected_style: styles[1].map(BString::from),
            style_gc: Cell::default(),
            border_style_gc: Cell::default(),
            selected_style_gc: Cell::default(),
            border_lines: lines,
            fs: ResolvedTarget::ZEROED,
            key: Key::NONE,
            m: MouseEvent::default(),
            s: Screen::default(),
            px: position.x,
            py: position.y,
            menu: Box::new(menu),
            choice: None,
            cb: callback,
        }
    }

    /// Returns the installed input and dismissal policy.
    pub(crate) fn flags(&self) -> MenuFlags {
        self.flags
    }

    /// Borrows the owned menu without changing its rows.
    pub(crate) fn menu(&self) -> &Menu {
        &self.menu
    }

    /// Returns the stored row index without filtering disabled rows or separators.
    pub(crate) fn choice(&self) -> Option<usize> {
        self.choice
    }

    /// Applies the menu's initial-selection rule to the stored choice.
    pub(crate) fn select_initial(&mut self, starting: i32) {
        self.choice = self
            .menu
            .initial_choice(starting);
    }

    /// Returns the saved target without resolving or validating it.
    pub(crate) fn fs(&self) -> ResolvedTarget {
        self.fs
    }

    /// Replaces the saved target without resolving or validating it.
    pub(crate) fn set_fs(&mut self, target: ResolvedTarget) {
        self.fs = target;
    }

    /// Copies the opening key and mouse report without retaining the borrowed input.
    pub(crate) fn set_opening_event(&mut self, event: MenuKeyInput<'_>) {
        self.key = event.key;
        self.m = *event.mouse;
    }

    /// Copies the opening command event only when an opening key was recorded.
    pub(crate) fn command_event(&self) -> Option<MenuCommandEvent> {
        if self.key != Key::NONE {
            Some(MenuCommandEvent {
                key: self.key,
                mouse: self.m,
            })
        } else {
            None
        }
    }

    /// Takes the one-shot completion, leaving cancellation with nothing to invoke.
    pub(crate) fn take_cb(&mut self) -> Option<MenuContinuation> {
        self.cb
            .take()
    }

    /// Applies menu input to the stored choice using the installed policy and geometry.
    pub(crate) fn dispatch_key(&mut self, event: MenuKeyInput<'_>) -> MenuDecision {
        self.menu
            .key(&mut self.choice, self.flags, self.px, self.py, self.border_lines, event)
    }

    /// Copies the target and owned style overrides for expansion outside the menu borrow.
    /// The array order is normal, selected, border; this does not change installed state.
    pub(crate) fn style_snapshot(&self) -> (ResolvedTarget, [Option<BString>; 3]) {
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

    /// Projects the displayed overlay bounds with padding and any border cells.
    /// Combines the geometry exposed by `menu_x()`, `menu_y()`, `menu_width()` and `menu_height()`.
    pub(crate) fn area(&self) -> Rect {
        Rect {
            origin: Point {
                x: self.px,
                y: self.py,
            },
            size: self
                .menu
                .size(self.border_lines),
        }
    }

    /// Port of `menu_get_cursor()`: projects the selected row or title row in window coordinates.
    pub fn cursor(&self) -> Point {
        let border = u32::from(self.border_lines != BoxLines::BOX_LINES_NONE);
        Point {
            x: self.px + 1 + border,
            y: match self.choice {
                None => self.py,
                Some(index) => self.py + border + index as u32,
            },
        }
    }

    /// Exclusively borrows the installed menu's owned drawing screen; does not redraw or run callbacks.
    pub fn screen(&mut self) -> &mut Screen {
        &mut self.s
    }

    /// Port of `menu_resize()`: clips the stored overlay origin to the new window size.
    /// Keeps menu dimensions and selection unchanged; this does not redraw or call completion.
    pub(crate) fn resize(&mut self, size: Size) {
        let menu_size = self
            .menu
            .size(self.border_lines);
        self.px = menu_clip_position(self.px, menu_size.width, size.width);
        self.py = menu_clip_position(self.py, menu_size.height, size.height);
    }

    /// Commits already expanded styles and redraws the menu's owned screen without callbacks.
    /// Drawing phase of `menu_update()`: clears first, draws the box and rows, then finishes the writer.
    pub(crate) fn update(
        &mut self,
        writer: WriterBorrow<'_>,
        inputs: &FormatDrawInputs<'_>,
        [style, selected, border]: [Cell; 3],
    ) {
        self.style_gc = style;
        self.selected_style_gc = selected;
        self.border_style_gc = border;
        let menu_state = self
            .menu
            .as_mut();
        let size = menu_state.size(self.border_lines);
        let mut ctx = ScreenWriter::start(writer, &mut self.s);
        ctx.clear_screen(Colour::Default);
        if self.border_lines != BoxLines::BOX_LINES_NONE {
            BoxDrawing::draw_box(
                inputs,
                &mut ctx,
                size.width,
                size.height,
                self.border_lines,
                Some(&self.border_style_gc),
                Some(menu_state.title_bytes()),
            );
        }
        draw_menu(
            inputs,
            &mut ctx,
            menu_state,
            self.choice,
            self.border_lines,
            MenuDrawStyle {
                normal: &self.style_gc,
                border: Some(&self.border_style_gc),
                selected: &self.selected_style_gc,
            },
        );
        ctx.finish();
    }
}

impl Drop for MenuState {
    /// Port of `menu_free_data()`: delivers any pending cancellation before freeing the screen.
    /// Completion is taken first so cancellation is one-shot even if teardown reenters its owner.
    fn drop(&mut self) {
        let continuation = self
            .cb
            .take();
        if let Some(continuation) = continuation {
            continuation.cancel();
        }
        self.s
            .free();
    }
}

/// Production cannot construct an arbitrary menu completion observer.
#[cfg(not(any(test, feature = "test-support")))]
pub mod probe {
    /// No production menu can carry an arbitrary completion callback.
    pub enum MenuProbe {}

    /// Eliminates the unreachable observer without invoking production callbacks.
    pub(super) fn cancel(probe: MenuProbe) {
        match probe {}
    }
}

/// Completion-stack observers use the production continuation representation. The observer is type-erased: its inputs
/// are the server's (`server::test_support::menu_probe`), so ui keeps only the observer and the cancellation step its
/// builder supplied, and does not name the context above it.
#[cfg(any(test, feature = "test-support"))]
pub mod probe {
    use std::any::Any;

    /// A one-shot completion observer and the step that runs it as a cancellation.
    pub struct MenuProbe {
        observer: Box<dyn Any>,
        cancel: fn(Box<dyn Any>),
    }

    impl MenuProbe {
        /// Owns an observer whose cancellation `cancel` performs.
        pub fn new(observer: Box<dyn Any>, cancel: fn(Box<dyn Any>)) -> Self {
            Self {
                observer,
                cancel,
            }
        }

        /// Transfers the one-shot observer to the input dispatcher that knows its type.
        pub fn into_inner(self) -> Box<dyn Any> {
            self.observer
        }
    }

    /// Cancels the menu: the observer runs once through its builder's cancellation step.
    pub(super) fn cancel(probe: MenuProbe) {
        (probe.cancel)(probe.observer);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    use super::{MenuContinuation, MenuState, Rect, Size};

    /// The menu's displayed overlay bounds.
    pub fn area(menu: &MenuState) -> Rect {
        menu.area()
    }

    /// Clips the menu's origin to the window size.
    pub fn resize(menu: &mut MenuState, size: Size) {
        menu.resize(size);
    }

    /// Applies the menu's initial-selection rule.
    pub fn select_initial(menu: &mut MenuState, starting: i32) {
        menu.select_initial(starting);
    }

    /// Takes the menu's one-shot completion.
    pub fn take_cb(menu: &mut MenuState) -> Option<MenuContinuation> {
        menu.take_cb()
    }

    /// The stored selected row, including disabled rows and separators.
    pub fn choice(menu: &MenuState) -> Option<usize> {
        menu.choice()
    }
}

#[cfg(test)]
mod tests {
    mod redraw {
        use super::super::{Cell, Colour, Key, Menu, MenuFlags, MenuState, MouseEvent, ResolvedTarget, Screen};
        use crate::format::FormatDrawInputs;
        use crate::kernel::border::BoxLines;
        use crate::kernel::cell::CellFlags;
        use crate::text::utf8::Utf8Char;
        use crate::ui::overlay::menu::MenuItemSpec;
        use crate::ui::test_support::ScreenOptions;

        /// Given a menu with one item, when redrawn, then the configured styles and label reach its owned screen.
        #[test]
        fn update_commits_styles_and_draws_the_item_label() {
            // Given
            let options = ScreenOptions::install();
            let fixture = options.ui();
            let ui = fixture.borrow();
            let mut menu = Menu::new(
                ui.mux()
                    .widths(),
                b"",
            );
            let client = fixture.client(b"menu-redraw");
            menu.add_item(
                ui,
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
            let size = menu.size(BoxLines::BOX_LINES_NONE);
            screen.init(ui.screen_resources(), size.width, size.height, 0);
            let mut state = MenuState {
                flags: MenuFlags::empty(),
                style: None,
                border_style: None,
                selected_style: None,
                style_gc: Cell::default(),
                border_style_gc: Cell::default(),
                selected_style_gc: Cell::default(),
                border_lines: BoxLines::BOX_LINES_NONE,
                fs: ResolvedTarget::ZEROED,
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
            ui.with_writer(|borrow| {
                state.update(
                    borrow,
                    &FormatDrawInputs {
                        style_links: ui
                            .formats()
                            .style_links(),
                        screen_resources: ui.screen_resources(),
                    },
                    styles,
                )
            });
            // Then
            assert_eq!([state.style_gc, state.selected_style_gc, state.border_style_gc], styles);
            let mut text = Vec::new();
            for column in 0..size.width {
                text.extend_from_slice(
                    state
                        .s
                        .grid()
                        .view_cell(column, 0)
                        .character
                        .as_bytes(),
                );
            }
            assert!(
                text.windows(4)
                    .any(|bytes| bytes == b"item"),
                "menu row {text:?}"
            );
            assert_eq!(text, b" item ");
        }

        #[test]
        fn update_preserves_title_separator_and_selected_row_cells() {
            let options = ScreenOptions::install();
            let fixture = options.ui();
            let ui = fixture.borrow();
            let client = fixture.client(b"menu-bordered-redraw");
            let mut menu = Menu::new(
                ui.mux()
                    .widths(),
                b"title",
            );
            for name in [b"one".as_slice(), b"", b"two"] {
                menu.add_item(
                    ui,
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
            let lines = BoxLines::BOX_LINES_SIMPLE;
            let size = menu.size(lines);
            assert_eq!((size.width, size.height), (9, 5));
            let mut screen = Screen::default();
            screen.init(ui.screen_resources(), size.width, size.height, 0);
            let mut state = MenuState {
                flags: MenuFlags::empty(),
                style: None,
                border_style: None,
                selected_style: None,
                style_gc: Cell::default(),
                border_style_gc: Cell::default(),
                selected_style_gc: Cell::default(),
                border_lines: lines,
                fs: ResolvedTarget::ZEROED,
                key: Key::NONE,
                m: MouseEvent::default(),
                s: screen,
                px: 0,
                py: 0,
                menu: Box::new(menu),
                choice: Some(2),
                cb: None,
            };
            let normal = Cell {
                foreground: Colour::Palette(3),
                background: Colour::Palette(4),
                ..Cell::default()
            };
            let selected = Cell {
                foreground: Colour::Palette(5),
                background: Colour::Palette(6),
                ..Cell::default()
            };
            let border = Cell {
                foreground: Colour::Palette(7),
                background: Colour::Palette(8),
                ..Cell::default()
            };
            let styles = [normal, selected, border];

            ui.with_writer(|borrow| {
                state.update(
                    borrow,
                    &FormatDrawInputs {
                        style_links: ui
                            .formats()
                            .style_links(),
                        screen_resources: ui.screen_resources(),
                    },
                    styles,
                )
            });

            assert_eq!([state.style_gc, state.selected_style_gc, state.border_style_gc], styles);
            let grid = state
                .s
                .grid();
            let box_cell = Cell {
                flags: CellFlags::NO_PALETTE,
                ..border
            };
            for (row, expected) in [b"+-title-+", b"| one   |", b"+-------+", b"| two   |", b"+-------+"]
                .into_iter()
                .enumerate()
            {
                let mut text = Vec::new();
                for (column, byte) in expected
                    .iter()
                    .enumerate()
                {
                    let cell = grid.view_cell(column as u32, row as u32);
                    let template = match (row, column) {
                        (1, 1..=7) => normal,
                        (3, 1..=7) => selected,
                        (2, _) => border,
                        _ => box_cell,
                    };
                    assert_eq!(
                        cell,
                        Cell {
                            character: Utf8Char::from_byte(*byte),
                            ..template
                        },
                        "cell at ({column}, {row})"
                    );
                    text.extend_from_slice(
                        cell.character
                            .as_bytes(),
                    );
                }
                assert_eq!(text, expected);
            }
        }
    }
}

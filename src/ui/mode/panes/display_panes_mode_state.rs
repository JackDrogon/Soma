//! Display-panes mode state, preview preparation and lifecycle, ported from tmux `window-panes.c`.

use super::flags::WindowPanesFlags;
use super::panes_view::{
    BorderMap, DisplayPanesArea, DisplayPanesScene, PreparedPane, PreparedPaneNumber, capture_preview,
    is_preview_pane_floating, pane_digit_origin, window_panes_clip_floating_pane,
    window_panes_get_floating_borders, window_panes_get_geometry,
};

use crate::emulator::screen_write::ScreenWriter;
use crate::format::FormatDrawInputs;
use crate::format::style_options::apply_style;
use crate::format::{FormatFlags, FormatTag, FormatTree};
use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
use crate::kernel::colour::Colour;
use crate::ui::UiBorrow;

use crate::config::options::OptionOwner;
use crate::kernel::geometry::{Point, Size};
use crate::kernel::target::ResolvedTarget;

use crate::emulator::screen::Screen;
use crate::emulator::screen::ScreenMode;
use crate::kernel::pane_id::PaneId;
use crate::queue::PreparedCommand;
use crate::ui::mode::list::ModePane;
use crate::{
    mux::window::WindowFlags,
    ui::mode::{ModeCtx, ModeFreed, UnzoomRequest, descriptor::WindowModeDescriptor, state::ModeStateScreen},
};

use crate::kernel::key::Key;
use crate::kernel::model_key::{LayoutNodeKey, PaneKey, SessionKey, WindowKey};
use std::cell::RefCell;

/// One display-panes entry's screens, source keys, hit areas and prepared selection owner.
/// Mirrors `struct window_panes_modedata`; source keys do not pin objects.
#[derive(Default)]
pub struct DisplayPanesModeState {
    /// Absent while command expansion temporarily owns it, or after teardown.
    selection: Option<Box<PreparedCommand>>,
    /// A retained state share must not restore its selection after teardown.
    freed: bool,
    pane: ModePane,
    session: Option<SessionKey>,
    source_session: Option<SessionKey>,
    source_window: Option<WindowKey>,
    screen: Option<Box<Screen>>,
    preview: Option<Box<Screen>>,
    delay: u32,
    ignore_keys: bool,
    zoomed: Option<bool>,
    areas: Vec<DisplayPanesArea>,
}

/// Borrowed UI inputs and copied mode/source keys used during potentially reentrant format expansion.
/// Holds no state borrow; source objects are rechecked after callbacks before drawing.
#[derive(Clone, Copy)]
struct DisplayPanesFormatContext<'a> {
    ui: UiBorrow<'a>,
    pane: ModePane,
    session: Option<SessionKey>,
    source_session: Option<SessionKey>,
    source_window: Option<WindowKey>,
}

/// Revalidated source window and optional session, without extending either object's lifetime.
/// Carries the result of `window_panes_get_source()` between preparation steps.
#[derive(Clone, Copy)]
struct DisplayPanesSource {
    session: Option<SessionKey>,
    window: WindowKey,
}

/// Pre-format source geometry and public IDs, without borrowing or pinning the source objects.
struct DisplayPanesSourceLayout {
    root: LayoutNodeKey,
    size: Size,
    tiled: Vec<u32>,
    floating: Vec<u32>,
}

impl DisplayPanesSource {
    /// Snapshots the saved-or-current layout and draw order before any number/style callbacks.
    ///
    /// # Panics
    /// Panics if a source window contains an unregistered pane or z-order key.
    fn snapshot(self, ui: UiBorrow<'_>) -> Option<DisplayPanesSourceLayout> {
        ui.mux()
            .with_registry(|registry| {
                let window = registry.window_storage(self.window)?;
                let root = window
                    .saved_layout_root()
                    .or_else(|| window.layout_root())?;
                let geometry = window
                    .layout()
                    .geometry(root);
                let mut tiled = Vec::with_capacity(
                    window
                        .pane_keys()
                        .count(),
                );
                for key in window.pane_keys() {
                    let pane = registry
                        .pane(key)
                        .expect("source pane");
                    if !is_preview_pane_floating(window, pane) {
                        tiled.push(
                            pane.id()
                                .get(),
                        );
                    }
                }
                let mut floating = Vec::with_capacity(
                    window
                        .z_order_keys()
                        .count(),
                );
                for key in window
                    .z_order_keys()
                    .rev()
                {
                    let pane = registry
                        .pane(key)
                        .expect("source z-order pane");
                    if is_preview_pane_floating(window, pane) {
                        floating.push(
                            pane.id()
                                .get(),
                        );
                    }
                }
                Some(DisplayPanesSourceLayout {
                    root,
                    size: Size {
                        width: geometry.sx,
                        height: geometry.sy,
                    },
                    tiled,
                    floating,
                })
            })
    }

    /// Builds a format target from current source relationships without pinning registry objects.
    /// Missing sessions or links remain absent; uses `window_panes_get_source()` target semantics.
    fn target(self, ui: UiBorrow<'_>) -> ResolvedTarget {
        ui.mux()
            .with_registry(|registry| {
                let session = self
                    .session
                    .and_then(|key| registry.session(key));
                let window = registry.window(self.window);
                let link = session.and_then(|session| {
                    registry
                        .winlinks()
                        .winlink_by_window(session.windows(), self.window)
                });
                let mut target = ResolvedTarget::ZEROED;
                target.session = session.and_then(|session| session.key());
                target.window = window.and_then(|window| window.key());
                target.winlink = link
                    .and_then(|key| registry.winlink(key))
                    .and_then(|winlink| winlink.key());
                target
            })
    }
}

impl<'a> DisplayPanesFormatContext<'a> {
    /// Copies format identities while the caller holds the mode state, without retaining that borrow.
    fn from_state(ui: UiBorrow<'a>, state: &DisplayPanesModeState) -> Self {
        Self {
            ui,
            pane: state.pane,
            session: state.session,
            source_session: state.source_session,
            source_window: state.source_window,
        }
    }

    /// Formats tiled numbers, floating numbers, then border style with no mode-state borrow.
    /// The scene retains only presentation values; all source identities are checked again before writes.
    fn prepare_scene(&self, layout: DisplayPanesSourceLayout, destination: Size) -> DisplayPanesScene {
        let mut tiled = Vec::with_capacity(
            layout
                .tiled
                .len(),
        );
        for pane_id in layout.tiled {
            if let Some(pane) = window_panes_prepare_pane(*self, pane_id, layout.root, layout.size, destination)
            {
                tiled.push(pane);
            }
        }
        let mut floating = Vec::with_capacity(
            layout
                .floating
                .len(),
        );
        for pane_id in layout.floating {
            if let Some(pane) = window_panes_prepare_pane(*self, pane_id, layout.root, layout.size, destination)
            {
                floating.push(pane);
            }
        }
        DisplayPanesScene {
            source: layout.size,
            destination,
            border_cell: self.border_cell(),
            tiled,
            floating,
        }
    }

    /// Rechecks floating border geometry at the layer's original write point, after all format callbacks.
    fn draw_floating_pane(
        &self,
        scene: &DisplayPanesScene,
        pane: &PreparedPane,
        areas: &mut Vec<DisplayPanesArea>,
        preview: Option<&Screen>,
        writer: &mut ScreenWriter<'_>,
    ) {
        let borders = self
            .ui
            .mux()
            .with_registry(|registry| {
                let key = registry.pane_key_by_id(PaneId::new(
                    pane.area
                        .id,
                ))?;
                let source_pane = registry.pane(key)?;
                let window = registry.window_storage(source_pane.window_key()?)?;
                Some(window_panes_get_floating_borders(source_pane, window, scene.source, scene.destination))
            });
        let Some(borders) = borders else { return };
        self.draw_pane(scene, pane, areas, preview, writer, borders);
    }

    /// Selects the live base screen or the fitting pre-zoom preview before passing concrete inputs to VIEW.
    /// Recheck and offscreen writes cannot dispatch callbacks, so no source can disappear between them.
    fn draw_pane(
        &self,
        scene: &DisplayPanesScene,
        pane: &PreparedPane,
        areas: &mut Vec<DisplayPanesArea>,
        preview: Option<&Screen>,
        writer: &mut ScreenWriter<'_>,
        borders: Option<(Point<i32>, Point<i32>)>,
    ) {
        let area = pane.area;
        let Some(pane_key) = self
            .ui
            .mux()
            .with_registry(|registry| registry.pane_key_by_id(PaneId::new(area.id)))
        else {
            return;
        };
        let preview = preview.filter(|screen| {
            let grid = screen.grid();
            Some(pane_key)
                == self
                    .pane
                    .key()
                && area.sx <= grid.width()
                && area.sy <= grid.height()
        });
        let inputs = FormatDrawInputs {
            style_links: self
                .ui
                .formats()
                .style_links(),
            screen_resources: self
                .ui
                .screen_resources(),
        };
        if let Some(preview) = preview {
            scene.draw_pane(pane, &inputs, preview, writer, areas, borders);
        } else {
            let screens = self
                .ui
                .mux()
                .screens();
            screens
                .with_pane(pane_key, |screens| {
                    scene.draw_pane(pane, &inputs, screens.base(), writer, areas, borders)
                })
                .expect("prepared pane screens are registered");
        }
    }

    /// Rechecks the source window and prefers its original session link, falling back to the mode session.
    /// Port of `window_panes_get_source()`; a missing window returns `None`, while a live window
    /// may be returned without a session. Does not retain registry borrows or pins.
    fn source(&self) -> Option<DisplayPanesSource> {
        self.ui
            .mux()
            .with_registry(|registry| {
                let window = self.source_window?;
                registry.window(window)?;
                let mut session = self
                    .source_session
                    .filter(|&key| {
                        registry
                            .session_records()
                            .is_alive(key)
                    });
                let linked = session.and_then(|key| {
                    registry
                        .winlinks()
                        .winlink_by_window(
                            registry
                                .session(key)?
                                .windows(),
                            window,
                        )
                });
                if linked.is_none() {
                    session = self
                        .session
                        .filter(|&key| {
                            registry
                                .session_records()
                                .is_alive(key)
                        });
                }
                Some(DisplayPanesSource {
                    session,
                    window,
                })
            })
    }

    /// Resolves a digit or unmodified letter through the source window's current pane index.
    /// Port of `window_panes_key_pane()`; unsupported keys, missing sources or absent indices
    /// return `None`, without changing selection or pinning the pane.
    fn pane_for_key(&self, mut key: Key) -> Option<PaneId> {
        let index = if key >= Key::from_char('0') && key <= Key::from_char('9') {
            (u64::from(key) - u64::from(b'0')) as u32
        } else if key
            .modifiers()
            .is_empty()
        {
            key = key.base();
            if key < Key::from_char('a') || key > Key::from_char('z') {
                return None;
            }
            (10 + u64::from(key) - u64::from(b'a')) as u32
        } else {
            return None;
        };
        let source = self.source()?;
        let base = self
            .ui
            .formats()
            .options(OptionOwner::Window(source.window))
            .number(b"pane-base-index") as u32;
        self.ui
            .mux()
            .with_registry(|registry| {
                let window = registry.window(source.window)?;
                let key = window.pane_at_index(index, base)?;
                Some(
                    registry
                        .pane(key)?
                        .id(),
                )
            })
    }

    /// Expands the mode window's border style after releasing registry borrows.
    /// Port of `window_panes_get_border_cell()`; the mode pane/window must remain live.
    /// Format callbacks may reenter, so this context owns only copied identities.
    fn border_cell(&self) -> Cell {
        let pane_key = self
            .pane
            .key()
            .expect("display-panes pane");
        let owner = self
            .ui
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .expect("display-panes pane");
                OptionOwner::Window(
                    pane.window_key()
                        .expect("display-panes window"),
                )
            });
        let target = self
            .ui
            .mux()
            .with_registry(|registry| {
                let session = self
                    .session
                    .and_then(|key| registry.session(key));
                let mut target = ResolvedTarget::ZEROED;
                target.session = session.and_then(|session| session.key());
                target.winlink = session
                    .and_then(|session| session.current_key())
                    .and_then(|key| registry.winlink(key))
                    .and_then(|winlink| winlink.key());
                target
            });
        let mut format_tree = FormatTree::new_with_defaults(
            self.ui
                .formats(),
            None,
            None,
            target.session,
            target.winlink,
            Some(pane_key),
        );
        let mut cell = GRID_DEFAULT_CELL;
        apply_style(
            &mut cell,
            self.ui
                .formats()
                .options(owner),
            b"display-panes-border-style",
            Some(&mut format_tree),
            || {
                FormatTree::new_no_jobs(
                    self.ui
                        .formats(),
                    None,
                    None,
                    FormatTag::None,
                    FormatFlags::NO_JOBS,
                )
            },
        );
        cell
    }

    /// Prepares a pane label and expands its style/format after releasing model borrows.
    /// Port of the preparation in `window_panes_draw_number()`; returns `None` when the label
    /// cannot fit or its source identities disappear. Format callbacks may reenter mode state.
    fn prepare_number(
        &self,
        pane_id: PaneId,
        pane_number: u32,
        width: u32,
        height: u32,
    ) -> Option<PreparedPaneNumber> {
        // Step 1: reject labels that cannot fit before resolving potentially reentrant styles.
        let label = format!("{pane_number}");
        let label_length = label.len();
        // Panes 10 through 34 also show a letter; C's `%c` wrote that one byte.
        let letter = if pane_number > 9 && pane_number < 35 {
            Some(b'a' + (pane_number - 10) as u8)
        } else {
            None
        };
        let letter_length = if letter.is_some() { 1 } else { 0 };
        if (width as usize) < label_length {
            return None;
        }

        // Step 2: expand colour first, then sample the format and choose the digit geometry.
        let (foreground, option_owner) = self.number_style(pane_id)?;
        let mut background = GRID_DEFAULT_CELL;
        background.background = foreground.foreground;
        let format = self
            .ui
            .formats()
            .options(option_owner)
            .string(b"display-panes-format");
        let has_format = !format.is_empty();
        let digit = pane_digit_origin(width, height, label_length as u32, letter_length, has_format)?;
        // Step 3: requery source relationships after style callbacks before expanding the optional format.
        let source = self.source()?;
        let target = source.target(self.ui);
        let (winlink, pane_key) = self
            .ui
            .mux()
            .with_registry(|registry| {
                let winlink = target
                    .winlink
                    .or_else(|| {
                        registry
                            .session(target.session?)?
                            .current_key()
                    });
                (winlink, registry.pane_key_by_id(pane_id))
            });
        let expanded_format = if has_format
            && target
                .session
                .is_some()
            && pane_key.is_some()
        {
            let mut formats = FormatTree::new_with_defaults(
                self.ui
                    .formats(),
                None,
                None,
                target.session,
                winlink,
                pane_key,
            );
            Some(formats.expand(&format))
        } else {
            None
        };
        Some(PreparedPaneNumber {
            digit,
            label,
            letter,
            foreground,
            background,
            has_format,
            expanded_format,
        })
    }

    /// Resolves and expands `window_panes_draw_number()`'s active/inactive colour without owner borrows.
    /// Missing pane/source identities suppress number rendering rather than styling a replacement pane.
    fn number_style(&self, pane_id: PaneId) -> Option<(Cell, OptionOwner)> {
        let source = self.source()?;
        let target = source.target(self.ui);
        let (pane_key, owner, active, winlink) = self
            .ui
            .mux()
            .with_registry(|registry| {
                let pane_key = registry.pane_key_by_id(pane_id)?;
                let pane = registry.pane(pane_key)?;
                let window = registry.window(pane.window_key()?)?;
                let mode_pane = registry.pane(
                    self.pane
                        .key()?,
                )?;
                let mode_window = registry.window(mode_pane.window_key()?)?;
                let winlink = target
                    .winlink
                    .or_else(|| {
                        registry
                            .session(target.session?)?
                            .current_key()
                    });
                Some((pane_key, mode_window.option_owner(), window.active_key() == Some(pane_key), winlink))
            })?;
        let style_name: &[u8] = if active {
            b"display-panes-active-colour"
        } else {
            b"display-panes-colour"
        };
        let mut format_tree = FormatTree::new_with_defaults(
            self.ui
                .formats(),
            None,
            None,
            target.session,
            winlink,
            Some(pane_key),
        );
        let links = format_tree.style_links();
        let foreground = self
            .ui
            .formats()
            .options(owner)
            .style(style_name, links, |text| format_tree.expand(&text));
        let foreground = foreground.map_or(GRID_DEFAULT_CELL, |style| style.cell);
        Some((foreground, owner))
    }
}

/// Prepares tiled separators, pane-status borders and joins through one temporary bitmap.
/// Port of `window_panes_draw_borders()`; window/root must be live. Empty destinations do
/// nothing; registry access ends before row-major writes to the caller's offscreen writer.
fn window_panes_prepare_borders(
    ui: UiBorrow<'_>,
    window_key: WindowKey,
    root: LayoutNodeKey,
    source: Size,
    destination: Size,
) -> Option<BorderMap> {
    if destination.width == 0 || destination.height == 0 {
        return None;
    }
    let mut map = BorderMap::new(destination);
    let status = crate::mux::window::Windows::new(ui.mux()).pane_status(window_key);
    ui.mux()
        .with_registry(|registry| {
            map.mark_window_borders(registry, window_key, root, source, status);
        });
    Some(map)
}

/// Resolves a visible source pane, scales/clips its content and prepares its number without a state borrow.
/// Port of the preparation in `window_panes_draw_pane()`; `root` belongs to the source window.
/// Returns `None` for missing/invisible panes, empty sizes, fully clipped content or absent indices;
/// number format expansion may reenter, so the resulting pane must be rechecked before drawing.
fn window_panes_prepare_pane(
    format_context: DisplayPanesFormatContext<'_>,
    pane_id: u32,
    root: LayoutNodeKey,
    source: Size,
    destination: Size,
) -> Option<PreparedPane> {
    // Step 1: resolve a visible source pane before sampling its status and scaled geometry.
    let ui = format_context.ui;
    let (pane_key, window_key) = resolve_preview_pane(ui, pane_id)?;
    if source.width == 0 || source.height == 0 || destination.width == 0 || destination.height == 0 {
        return None;
    }
    // Step 2: reserve status and floating borders before resolving the current pane index.
    let status = crate::mux::window::Windows::new(ui.mux()).pane_status(window_key);
    let geometry = ui
        .mux()
        .with_registry(|registry| {
            let pane = registry.pane(pane_key)?;
            let window = registry.window_storage(window_key)?;
            let mut area = window_panes_get_geometry(pane, window, root, source, destination, status)?;
            let borders = window_panes_get_floating_borders(pane, window, source, destination);
            if !window_panes_clip_floating_pane(borders, destination, &mut area) {
                return None;
            }
            Some(area)
        })?;
    let base = ui
        .formats()
        .options(OptionOwner::Window(window_key))
        .number(b"pane-base-index") as u32;
    let pane_number = ui
        .mux()
        .with_registry(|registry| {
            registry
                .window(window_key)
                .and_then(|window| window.pane_index(pane_key, base))
        })?;
    let Point {
        x,
        y,
    } = geometry.origin;
    let Size {
        width: sx,
        height: sy,
    } = geometry.size;
    let area = DisplayPanesArea {
        id: pane_id,
        x,
        y,
        sx,
        sy,
    };
    // Step 3: expand the number only after geometry/index checks; callbacks may invalidate the pane again.
    let number = format_context.prepare_number(PaneId::new(pane_id), pane_number, area.sx, area.sy);
    Some(PreparedPane {
        area,
        number,
    })
}

/// Resolves `window_panes_draw_pane()`'s visibility and layout-cell prerequisites without retaining model borrows.
fn resolve_preview_pane(ui: UiBorrow<'_>, pane_id: u32) -> Option<(PaneKey, WindowKey)> {
    ui.mux()
        .with_registry(|registry| {
            let key = registry.pane_key_by_id(PaneId::new(pane_id))?;
            let pane = registry.pane(key)?;
            let window_key = pane.window_key()?;
            let window = registry.window_storage(window_key)?;
            if pane
                .saved_layout_cell()
                .is_none()
                && !pane.is_visible(window)
            {
                return None;
            }
            pane.saved_layout_cell()
                .or_else(|| pane.layout_cell())?;
            Some((key, window_key))
        })
}

impl ModeStateScreen for DisplayPanesModeState {
    fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        read(self.screen())
    }

    fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        access(&mut self.screen)
    }
}

pub static WINDOW_PANES_MODE: WindowModeDescriptor =
    WindowModeDescriptor::new(crate::ui::mode::ModeKind::Panes, "panes-mode", WindowPanesFlags::all());

impl DisplayPanesModeState {
    /// Installs the selection owner after preparation or command expansion.
    pub fn set_selection(&mut self, selection: Option<Box<PreparedCommand>>) {
        self.selection = selection;
    }

    /// Transfers the selection owner out while command expansion may reenter teardown.
    pub fn take_selection(&mut self) -> Option<Box<PreparedCommand>> {
        self.selection
            .take()
    }

    /// Reports whether teardown has forbidden restoring a temporarily transferred selection.
    pub fn freed(&self) -> bool {
        self.freed
    }

    /// Samples `window_panes_init()` geometry and preexisting zoom before command admission.
    ///
    /// # Panics
    /// Panics if the mode pane or supplied window key is not registered.
    pub fn initial_geometry(context: &ModeCtx<'_>, window_key: WindowKey) -> (ModePane, u32, u32, bool) {
        context
            .ui()
            .mux()
            .with_registry_and_screens(|registry, screens| {
                let pane = registry
                    .pane(context.pane_key())
                    .expect("display-panes pane");
                let grid = screens
                    .get(context.pane_key())
                    .expect("display-panes screens are registered")
                    .base()
                    .grid();
                let window = registry
                    .window(window_key)
                    .expect("display-panes window");
                let zoomed = window
                    .flags()
                    .contains(WindowFlags::ZOOMED);
                (ModePane::new(pane), grid.width(), grid.height(), zoomed)
            })
    }

    /// Allocates the mode screen at the original initialization point, before command preparation.
    pub fn with_screen(ui: UiBorrow<'_>, pane: ModePane, session: Option<SessionKey>, size: Size) -> Self {
        let mut data = Self {
            screen: Some(Box::default()),
            pane,
            session,
            ..Default::default()
        };
        data.screen_mut()
            .init(ui.screen_resources(), size.width, size.height, 0);
        data.screen_mut()
            .remove_mode(ScreenMode::CURSOR);
        data
    }

    /// Records the parsed `display-panes` options before the state is installed.
    /// `origin` is the `-s` source or the target; `zoomed` is `None` under `-Z`, otherwise the prior zoom.
    pub fn configure(&mut self, origin: &ResolvedTarget, delay: u32, ignore_keys: bool, zoomed: Option<bool>) {
        // The command's target flags resolved a live session and window before the mode was opened.
        self.source_session = origin.session;
        self.source_window = origin.window;
        self.delay = delay;
        self.ignore_keys = ignore_keys;
        self.zoomed = zoomed;
    }

    /// Whether `-N` asked for keys and mouse hits to be ignored rather than selecting a pane.
    pub fn ignores_keys(&self) -> bool {
        self.ignore_keys
    }

    /// Resolves a key through the source window's pane index without holding the state borrow.
    /// Returns `None` for unsupported keys, a missing source or an absent index.
    pub fn pane_for_key(state: &RefCell<Self>, ui: UiBorrow<'_>, key: Key) -> Option<PaneId> {
        let format_context = DisplayPanesFormatContext::from_state(ui, &state.borrow());
        format_context.pane_for_key(key)
    }

    /// Clears hit areas and frees the preview and mode screens at mode teardown.
    fn free_screens(&mut self) {
        self.clear_areas();
        if let Some(mut preview) = self
            .preview
            .take()
        {
            preview.free();
        }
        self.screen_mut()
            .free();
    }

    fn screen(&self) -> &Screen {
        self.screen
            .as_deref()
            .expect("mode screen is with its writer")
    }

    fn screen_mut(&mut self) -> &mut Screen {
        self.screen
            .as_deref_mut()
            .expect("mode screen is with its writer")
    }

    /// Stores the installed state's base preview; the caller zooms the mode pane only afterwards.
    pub fn set_preview(context: &ModeCtx<'_>) {
        let state = context.state::<DisplayPanesModeState>();
        let pane = state
            .borrow()
            .pane;
        let preview = Self::capture_preview(context.ui(), pane);
        state
            .borrow_mut()
            .preview = Some(preview);
    }

    /// Captures visible base cells without history before temporarily zooming the mode pane.
    /// Port of `window_panes_set_preview()`; the pane must be live. Finishes the offscreen writer
    /// before restoring the source mode and cursor into the owned snapshot.
    fn capture_preview(ui: UiBorrow<'_>, pane: ModePane) -> Box<Screen> {
        let screens = ui
            .mux()
            .screens();
        screens
            .with_pane(
                pane.key()
                    .expect("display-panes pane"),
                |pane| {
                    let resources = ui.screen_resources();
                    ui.with_writer(|borrow| capture_preview(pane.base(), resources, borrow))
                },
            )
            .expect("display-panes screens are registered")
    }

    fn clear_areas(&mut self) {
        self.areas
            .clear();
    }

    /// Hit-tests in reverse draw order so floating previews win; returns `None` outside all areas.
    /// Port of `window_panes_find_pane()`; the returned public ID is resolved again before drawing.
    pub fn pane_at(&self, x: u32, y: u32) -> Option<PaneId> {
        for area in self
            .areas
            .iter()
            .rev()
        {
            if x >= area.x && x < area.x + area.sx && y >= area.y && y < area.y + area.sy {
                return Some(PaneId::new(area.id));
            }
        }
        None
    }

    /// Prepares panes and styles without a state borrow, revalidates the source, then renders the preview.
    /// Port of `window_panes_draw_screen()`; absent sources/layouts leave the screen unchanged.
    /// Draws tiled content, tiled borders, then floating clear/content/borders in z-order; finishes
    /// and drops the writer and state borrow before marking the mode pane for redraw.
    pub fn draw_screen(context: &mut ModeCtx<'_>) {
        // Step 1: snapshot source geometry and draw-order IDs before any per-pane format callbacks.
        let ui = context.ui();
        let state = context.state::<DisplayPanesModeState>();
        let (format_context, destination) = {
            let data = state.borrow();
            let grid = data
                .screen()
                .grid();
            (
                DisplayPanesFormatContext::from_state(ui, &data),
                Size {
                    width: grid.width(),
                    height: grid.height(),
                },
            )
        };
        let Some(source) = format_context.source() else {
            return;
        };
        let Some(layout) = source.snapshot(ui) else {
            return;
        };
        // Step 2: prepare tiled and floating numbers in order, without a mode-state borrow.
        let scene = format_context.prepare_scene(layout, destination);
        // Step 3: revalidate source after callbacks, render layers, then release state before marking redraw.
        let state = context.state::<DisplayPanesModeState>();
        let mut data = state.borrow_mut();
        if !data.draw_prepared(ui, &scene) {
            return;
        }
        drop(data);
        ui.mux()
            .screens()
            .mark_redraw(context.pane_key());
    }

    /// Renders prepared `window_panes_draw_screen()` layers under one mode borrow after source revalidation.
    /// Returns whether a frame was written; tiled borders precede floating layers and writer finish precedes return.
    ///
    /// # Panics
    /// Panics if the installed mode screen is already leased to another writer.
    fn draw_prepared(&mut self, ui: UiBorrow<'_>, scene: &DisplayPanesScene) -> bool {
        let format_context = DisplayPanesFormatContext::from_state(ui, self);
        let Some(source) = format_context.source() else {
            return false;
        };
        let root = ui
            .mux()
            .with_registry(|registry| {
                let window = registry.window_storage(source.window)?;
                window
                    .saved_layout_root()
                    .or_else(|| window.layout_root())
            });
        let Some(root) = root else {
            return false;
        };
        let DisplayPanesModeState {
            screen,
            preview,
            areas,
            ..
        } = self;
        areas.clear();
        let screen = screen
            .as_deref_mut()
            .expect("mode screen is with its writer");
        ui.with_writer(|borrow| {
            let mut writer = ScreenWriter::start(borrow, screen);
            writer.clear_screen(Colour::Default);
            for pane in &scene.tiled {
                format_context.draw_pane(scene, pane, areas, preview.as_deref(), &mut writer, None);
            }
            if let Some(map) =
                window_panes_prepare_borders(ui, source.window, root, scene.source, scene.destination)
            {
                map.draw(&mut writer, &scene.border_cell);
            }
            for pane in &scene.floating {
                format_context.draw_floating_pane(scene, pane, areas, preview.as_deref(), &mut writer);
            }
            writer.finish();
        });
        true
    }
}
/// Resizes the installed mode screen, ends its state borrow, then prepares and redraws the preview.
/// Port of `window_panes_resize()`; format expansion during redraw may reenter the mode.
pub(crate) fn window_panes_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    {
        let state = context.state::<DisplayPanesModeState>();
        state
            .borrow_mut()
            .screen_mut()
            .resize(sx, sy, false);
    }
    DisplayPanesModeState::draw_screen(context);
}

/// Removes the timer and frees mode resources, returning redraw, unzoom and client-pin release data.
/// Port of `window_panes_free()`; the caller releases the pin after unzoom and before restoring the next mode.
pub(crate) fn window_panes_mode_teardown(context: &mut ModeCtx<'_>) -> ModeFreed {
    // Step 1: cancel the timer before taking the selection out of the retained state.
    let (_, owner) = context.deadline_owner();
    let mux = context
        .ui()
        .mux();
    mux.deadlines()
        .remove_owner(owner);
    let state = context.state::<DisplayPanesModeState>();
    let mut data = state.borrow_mut();
    data.freed = true;
    let released_pin = data
        .selection
        .take()
        .and_then(|mut prepared| prepared.take_pin());
    let unzoom = if data.zoomed == Some(false) {
        Some(UnzoomRequest {
            window: context.window_key(),
        })
    } else {
        None
    };
    let redraw_window = Some(context.window_key());

    // Step 2: free presentation resources; the caller settles the returned pin at the C release point.
    data.free_screens();
    ModeFreed {
        unzoom,
        redraw_window,
        released_pin,
    }
}

#[cfg(test)]
mod tests {
    mod layers {
        use super::super::{
            DisplayPanesArea, DisplayPanesModeState, DisplayPanesScene, PreparedPane, PreparedPaneNumber,
        };
        use crate::emulator::test_support::grid::view_set_cell;
        use crate::kernel::attributes::CellAttributes;
        use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
        use crate::kernel::colour::Colour;
        use crate::kernel::geometry::Size;
        use crate::kernel::pane_id::PaneId;
        use crate::mux::spawn::SpawnFlags;
        use crate::mux::test_support::layout_tree;
        use crate::text::utf8::Utf8Char;
        use crate::ui::mode::list::ModePane;
        use crate::ui::test_support::ScreenOptions;

        /// Pins tiled copy, borders, overlapping floating layers and reverse-order mouse precedence.
        #[test]
        fn layers_and_hit_areas_match_the_golden() {
            let options = ScreenOptions::install();
            let fixture = options.ui();
            let ui = fixture.borrow();
            let mux = ui.mux();
            let size = Size {
                width: 11,
                height: 5,
            };
            let (window, left, right) = fixture.split_window(11, 5);
            let floats = [(); 2].map(|_| fixture.add_pane(window, None, SpawnFlags::FULLSIZE));
            mux.with_registry_mut(|registry| {
                let owner = registry
                    .window_mut(window)
                    .unwrap();
                owner
                    .options_mut()
                    .set_number(b"pane-border-status", 0);
                let root = owner
                    .layout_root()
                    .unwrap();
                let cells = floats
                    .into_iter()
                    .zip([3, 5])
                    .map(|(key, x)| {
                        let tree = owner.layout_mut();
                        let cell = layout_tree::create(tree, Some(root));
                        tree.set_size(cell, 3, 1, x, 2);
                        tree.set_floating(cell, true);
                        layout_tree::make_leaf(tree, cell, key);
                        layout_tree::append(tree, root, cell);
                        (key, cell)
                    })
                    .collect::<Vec<_>>();
                for (key, cell) in cells {
                    registry
                        .pane_mut(key)
                        .unwrap()
                        .set_layout_cell(Some(cell));
                }
            });
            let pane = mux.with_registry(|registry| {
                ModePane::new(
                    registry
                        .pane(left)
                        .unwrap(),
                )
            });
            let mut data = DisplayPanesModeState::with_screen(ui, pane, None, size);
            data.source_window = Some(window);
            for (key, byte) in [(left, b'P'), (right, b'R'), (floats[0], b'a'), (floats[1], b'b')] {
                mux.screens()
                    .with_pane_mut(key, |screens| {
                        let screen = screens.base_mut();
                        let grid = screen.grid_mut();
                        for y in 0..grid.height() {
                            for x in 0..grid.width() {
                                view_set_cell(
                                    grid,
                                    x,
                                    y,
                                    &Cell {
                                        character: Utf8Char::from_byte(byte),
                                        ..GRID_DEFAULT_CELL
                                    },
                                );
                            }
                        }
                    })
                    .unwrap();
            }
            data.preview = Some(DisplayPanesModeState::capture_preview(ui, pane));
            mux.screens()
                .with_pane_mut(left, |screens| {
                    view_set_cell(
                        screens
                            .base_mut()
                            .grid_mut(),
                        0,
                        0,
                        &Cell {
                            character: Utf8Char::from_byte(b'L'),
                            ..GRID_DEFAULT_CELL
                        },
                    );
                })
                .unwrap();
            let ids = [left, right, floats[0], floats[1]].map(|key| {
                mux.with_registry(|registry| {
                    registry
                        .pane(key)
                        .unwrap()
                        .id()
                        .get()
                })
            });
            let areas = [
                DisplayPanesArea {
                    id: ids[0],
                    x: 0,
                    y: 0,
                    sx: 5,
                    sy: 5,
                },
                DisplayPanesArea {
                    id: ids[1],
                    x: 6,
                    y: 0,
                    sx: 5,
                    sy: 5,
                },
                DisplayPanesArea {
                    id: ids[2],
                    x: 3,
                    y: 2,
                    sx: 3,
                    sy: 1,
                },
                DisplayPanesArea {
                    id: ids[3],
                    x: 5,
                    y: 2,
                    sx: 3,
                    sy: 1,
                },
            ];
            let tiled = [
                PreparedPane {
                    area: areas[0],
                    number: None,
                },
                PreparedPane {
                    area: DisplayPanesArea {
                        id: u32::MAX,
                        ..areas[0]
                    },
                    number: None,
                },
                PreparedPane {
                    area: areas[1],
                    number: None,
                },
            ];
            let foreground = Cell {
                foreground: Colour::Palette(2),
                attributes: CellAttributes::BRIGHT,
                ..GRID_DEFAULT_CELL
            };
            let floating = [2, 3].map(|index| PreparedPane {
                area: areas[index],
                number: Some(PreparedPaneNumber {
                    digit: super::super::pane_digit_origin(3, 1, 1, 0, false).unwrap(),
                    label: (index - 1).to_string(),
                    letter: None,
                    foreground,
                    background: GRID_DEFAULT_CELL,
                    has_format: false,
                    expanded_format: None,
                }),
            });
            let scene = DisplayPanesScene {
                source: size,
                destination: size,
                border_cell: GRID_DEFAULT_CELL,
                tiled: tiled.into(),
                floating: floating.into(),
            };
            assert!(data.draw_prepared(ui, &scene));
            for (y, expected) in [b"PPPPPxRRRRR", b"PPlqlqqqkRR", b"PPxaxb2bxRR", b"PPmqmqqqjRR", b"PPPPPxRRRRR"]
                .into_iter()
                .enumerate()
            {
                for (x, &byte) in expected
                    .iter()
                    .enumerate()
                {
                    let mut golden = if byte == b'2' { foreground } else { GRID_DEFAULT_CELL };
                    if b"xlqkmj".contains(&byte) {
                        golden
                            .attributes
                            .insert(CellAttributes::CHARSET);
                    }
                    golden.character = Utf8Char::from_byte(byte);
                    assert_eq!(
                        data.screen()
                            .grid()
                            .view_cell(x as u32, y as u32),
                        golden,
                        "x={x}, y={y}"
                    );
                }
            }
            let actual = data
                .areas
                .iter()
                .map(|area| (area.id, area.x, area.y, area.sx, area.sy))
                .collect::<Vec<_>>();
            let expected = areas.map(|area| (area.id, area.x, area.y, area.sx, area.sy));
            assert_eq!(actual, expected);
            for (x, y, id) in [
                (0, 0, Some(ids[0])),
                (4, 2, Some(ids[2])),
                (5, 2, Some(ids[3])),
                (8, 2, Some(ids[1])),
                (5, 1, None),
                (11, 0, None),
            ] {
                assert_eq!(data.pane_at(x, y), id.map(PaneId::new), "x={x}, y={y}");
            }
            // Revalidation failure must not clear the preceding frame or its hit areas.
            data.source_window = None;
            assert!(!data.draw_prepared(ui, &scene));
            assert_eq!(
                data.areas
                    .len(),
                4
            );
            assert_eq!(
                data.screen()
                    .grid()
                    .view_cell(6, 2)
                    .character
                    .as_bytes(),
                b"2"
            );
        }
    }

    mod prepared_pane_number {
        use super::super::{PreparedPaneNumber, pane_digit_origin};
        use crate::format::FormatDrawInputs;
        use crate::kernel::attributes::CellAttributes;
        use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
        use crate::kernel::colour::Colour;
        use crate::text::utf8::Utf8Char;
        use crate::ui::test_support::render;

        /// Every block digit preserves its five-row mask, background style and pane-relative offset.
        #[test]
        fn number_glyphs_match_the_cell_golden() {
            let masks = [
                ["#####", "#...#", "#...#", "#...#", "#####"],
                ["....#", "....#", "....#", "....#", "....#"],
                ["#####", "....#", "#####", "#....", "#####"],
                ["#####", "....#", "#####", "....#", "#####"],
                ["#...#", "#...#", "#####", "....#", "....#"],
                ["#####", "#....", "#####", "....#", "#####"],
                ["#####", "#....", "#####", "#...#", "#####"],
                ["#####", "....#", "....#", "....#", "....#"],
                ["#####", "#...#", "#####", "#...#", "#####"],
                ["#####", "#...#", "#####", "....#", "#####"],
            ];
            let background = Cell {
                background: Colour::Palette(4),
                ..GRID_DEFAULT_CELL
            };
            for (digit, mask) in masks
                .into_iter()
                .enumerate()
            {
                let number = PreparedPaneNumber {
                    digit: pane_digit_origin(5, 5, 1, 0, false).unwrap(),
                    label: digit.to_string(),
                    letter: None,
                    foreground: GRID_DEFAULT_CELL,
                    background,
                    has_format: false,
                    expanded_format: None,
                };
                let rows = render(7, 7, |ui, writer| {
                    for row in 0..7 {
                        writer.cursor_move(Some(0), Some(row), false);
                        writer.puts(&GRID_DEFAULT_CELL, |out| out.bytes(b"......."));
                    }
                    number.draw(
                        &FormatDrawInputs {
                            style_links: ui
                                .formats()
                                .style_links(),
                            screen_resources: ui.screen_resources(),
                        },
                        writer,
                        1,
                        1,
                        5,
                        5,
                    );
                });
                for (y, row) in rows
                    .iter()
                    .enumerate()
                {
                    for (x, cell) in row
                        .iter()
                        .enumerate()
                    {
                        let filled =
                            (1..6).contains(&x) && (1..6).contains(&y) && mask[y - 1].as_bytes()[x - 1] == b'#';
                        let expected = if filled {
                            background
                        } else {
                            Cell {
                                character: Utf8Char::from_byte(b'.'),
                                ..GRID_DEFAULT_CELL
                            }
                        };
                        assert_eq!(*cell, expected, "digit={digit}, x={x}, y={y}");
                    }
                }
            }
        }

        /// Text fallback keeps its letter spacing and clips the prepared format at the pane origin.
        #[test]
        fn text_number_letter_and_format_match_the_cell_golden() {
            let foreground = Cell {
                attributes: CellAttributes::BRIGHT,
                foreground: Colour::Palette(2),
                ..GRID_DEFAULT_CELL
            };
            let number = PreparedPaneNumber {
                digit: pane_digit_origin(6, 3, 2, 1, true).unwrap(),
                label: "10".into(),
                letter: Some(b'a'),
                foreground,
                background: GRID_DEFAULT_CELL,
                has_format: true,
                expanded_format: Some(
                    b"abcdefghi"
                        .as_slice()
                        .into(),
                ),
            };
            let rows = render(8, 5, |ui, writer| {
                number.draw(
                    &FormatDrawInputs {
                        style_links: ui
                            .formats()
                            .style_links(),
                        screen_resources: ui.screen_resources(),
                    },
                    writer,
                    1,
                    1,
                    6,
                    3,
                );
            });
            for (y, (row, expected)) in rows
                .iter()
                .zip([b"        ", b" abcdef ", b"  10 a  ", b"        ", b"        "])
                .enumerate()
            {
                for (x, (cell, &byte)) in row
                    .iter()
                    .zip(expected)
                    .enumerate()
                {
                    let styled = (y == 1 && (1..7).contains(&x)) || (y == 2 && (2..6).contains(&x));
                    let mut golden = if styled { foreground } else { GRID_DEFAULT_CELL };
                    golden.character = Utf8Char::from_byte(byte);
                    assert_eq!(*cell, golden, "x={x}, y={y}");
                }
            }
        }

        #[test]
        fn a_pane_narrower_than_the_number_draws_nothing() {
            assert!(pane_digit_origin(1, 10, 2, 0, false).is_none());
        }

        #[test]
        fn a_short_pane_centres_plain_text() {
            let digit = pane_digit_origin(10, 3, 2, 0, false).expect("text fits");
            assert!(!digit.big);
            assert_eq!(digit.width, 2);
            assert_eq!(digit.px, 4);
            assert_eq!(digit.py, 1);
        }

        #[test]
        fn a_large_pane_centres_the_five_row_digit_box() {
            // width = 2 * 6 - 1 = 11. sx 21 -> px 5. sy 9 -> py 2.
            let digit = pane_digit_origin(21, 9, 2, 0, false).expect("digits fit");
            assert!(digit.big);
            assert_eq!(digit.width, 11);
            assert_eq!(digit.px, 5);
            assert_eq!(digit.py, 2);
        }
    }

    mod geometry {
        use crate::emulator::test_support::screen_write::render;
        use crate::kernel::attributes::CellAttributes;
        use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
        use crate::kernel::colour::Colour;
        use crate::kernel::geometry::{Point, Rect, Size};
        use crate::mux::test_support::{layout_tree, pane};
        use crate::mux::window::{LayoutCellKind, PaneStatus};
        use crate::text::utf8::Utf8Char;
        use crate::ui::mode::panes::panes_view::{
            window_panes_clear_floating_area, window_panes_clip_floating_pane,
            window_panes_draw_floating_border, window_panes_get_floating_borders, window_panes_get_geometry,
        };

        /// Saved geometry, status reservations and scaled floating layers retain their exact cells.
        #[test]
        fn saved_geometry_status_and_floating_clip_match_the_golden() {
            let mut window = crate::mux::test_support::window_empty();
            let tree = window.layout_mut();
            let root = layout_tree::create(tree, None);
            layout_tree::set_kind(tree, root, LayoutCellKind::LAYOUT_TOPBOTTOM);
            tree.set_size(root, 12, 10, 0, 0);
            let saved = layout_tree::create(tree, Some(root));
            tree.set_size(saved, 7, 6, 3, 3);
            layout_tree::append(tree, root, saved);
            let current = layout_tree::create(tree, None);
            tree.set_size(current, 1, 1, 0, 0);
            let mut pane = pane::empty();
            pane.set_layout_cell(Some(current));
            pane.set_saved_layout_cell(Some(saved));
            let source = Size {
                width: 12,
                height: 10,
            };
            let destination = Size {
                width: 6,
                height: 5,
            };
            for (status, y, height) in
                [(PaneStatus::Off, 1, 3), (PaneStatus::Top, 2, 2), (PaneStatus::Bottom, 1, 2)]
            {
                assert_eq!(
                    window_panes_get_geometry(&pane, &window, root, source, destination, status),
                    Some(Rect {
                        origin: Point {
                            x: 1,
                            y
                        },
                        size: Size {
                            width: 4,
                            height
                        },
                    }),
                );
            }
            assert_eq!(
                window_panes_get_geometry(
                    &pane,
                    &window,
                    root,
                    source,
                    Size {
                        width: 24,
                        height: 20
                    },
                    PaneStatus::Off,
                ),
                Some(Rect {
                    origin: Point {
                        x: 3,
                        y: 3
                    },
                    size: Size {
                        width: 7,
                        height: 6
                    },
                }),
            );
            assert_eq!(
                window_panes_get_geometry(&pane, &window, root, source, Size::default(), PaneStatus::Off),
                None,
            );

            window
                .layout_mut()
                .set_floating(saved, true);
            let borders = window_panes_get_floating_borders(&pane, &window, source, destination);
            assert_eq!(
                borders,
                Some((
                    Point {
                        x: 1,
                        y: 1
                    },
                    Point {
                        x: 5,
                        y: 4
                    }
                ))
            );
            let mut area =
                window_panes_get_geometry(&pane, &window, root, source, destination, PaneStatus::Off).unwrap();
            assert!(window_panes_clip_floating_pane(borders, destination, &mut area));
            assert_eq!(
                area,
                Rect {
                    origin: Point {
                        x: 2,
                        y: 2
                    },
                    size: Size {
                        width: 3,
                        height: 2
                    },
                }
            );
            let template = Cell {
                attributes: CellAttributes::BRIGHT,
                foreground: Colour::Palette(2),
                ..GRID_DEFAULT_CELL
            };
            let rows = render(6, 5, |writer| {
                for y in 0..5 {
                    writer.cursor_move(Some(0), Some(y), false);
                    writer.puts(&GRID_DEFAULT_CELL, |out| out.bytes(b"......"));
                }
                window_panes_clear_floating_area(writer, borders, destination);
                writer.cursor_move(
                    Some(
                        area.origin
                            .x,
                    ),
                    Some(
                        area.origin
                            .y,
                    ),
                    false,
                );
                writer.put_char(&GRID_DEFAULT_CELL, b'p');
                window_panes_draw_floating_border(writer, borders, &template, destination);
            });
            for (row, expected) in rows
                .iter()
                .zip([b"......", b".lqqqk", b".xp  x", b".x   x", b".mqqqj"])
            {
                for (cell, &byte) in row
                    .iter()
                    .zip(expected)
                {
                    let mut golden = if b"lqkxjm".contains(&byte) {
                        let mut border = template;
                        border
                            .attributes
                            .insert(CellAttributes::CHARSET);
                        border
                    } else {
                        GRID_DEFAULT_CELL
                    };
                    golden.character = Utf8Char::from_byte(byte);
                    assert_eq!(*cell, golden);
                }
            }
        }
    }

    use super::DisplayPanesModeState;
    use crate::emulator::screen::ScreenMode;
    use crate::emulator::screen_write::ScreenWriter;
    use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
    use crate::kernel::colour::Colour;
    use crate::kernel::geometry::Point;
    use crate::text::utf8::Utf8Char;
    use crate::ui::mode::list::ModePane;

    mod preview {
        use super::{
            Cell, Colour, DisplayPanesModeState, GRID_DEFAULT_CELL, ModePane, Point, ScreenMode, ScreenWriter,
            Utf8Char,
        };
        use crate::emulator::test_support::grid::{scroll_history, set_cell, view_set_cell};
        use crate::emulator::test_support::screen_write::{mode_clear, mode_set};
        use crate::mux::test_support::{model_registry, pane};
        use crate::ui::test_support::ScreenOptions;

        /// Given a pane with history and a hidden cursor, when captured, then visible cells, modes and cursor survive.
        #[test]
        fn capture_keeps_visible_cells_modes_and_cursor_without_history() {
            // Given
            let options = ScreenOptions::install();
            let fixture = options.ui();
            let ui = fixture.borrow();
            let pane = pane::empty();
            let settings = crate::mux::emulator_settings::default_emulator_settings().window_defaults;
            let mut screens = crate::emulator::PaneScreens::new(settings);
            let source = screens.base_mut();
            source.init(ui.screen_resources(), 4, 2, 5);
            set_cell(
                source.grid_mut(),
                0,
                0,
                &Cell {
                    character: Utf8Char::from_byte(b'h'),
                    ..GRID_DEFAULT_CELL
                },
            );
            scroll_history(source.grid_mut(), ui.history_clock(), Colour::Default);
            for (row, byte) in (*b"ab")
                .into_iter()
                .enumerate()
            {
                view_set_cell(
                    source.grid_mut(),
                    0,
                    row as u32,
                    &Cell {
                        character: Utf8Char::from_byte(byte),
                        ..GRID_DEFAULT_CELL
                    },
                );
            }
            ui.with_writer(|borrow| {
                let mut writer = ScreenWriter::start(borrow, &mut *source);
                mode_clear(&mut writer, ScreenMode::CURSOR);
                mode_set(&mut writer, ScreenMode::MOUSE_ALL | ScreenMode::BRACKET_PASTE);
                writer.cursor_move(Some(3), Some(1), false);
                writer.finish();
            });
            let expected_mode = source.mode();
            assert_eq!(
                source
                    .grid()
                    .history_size(),
                1
            );
            let key = ui
                .mux()
                .with_registry_and_screens_mut(|registry, records| {
                    let id = model_registry::allocate_pane_id(registry);
                    let key = model_registry::insert_pane(registry, pane);
                    pane::bind(
                        registry
                            .pane_mut(key)
                            .unwrap(),
                        id,
                        key,
                    );
                    records
                        .register(key, screens)
                        .unwrap();
                    key
                });
            let pane = ui
                .mux()
                .with_registry(|registry| {
                    ModePane::new(
                        registry
                            .pane(key)
                            .unwrap(),
                    )
                });

            // When
            let preview = DisplayPanesModeState::capture_preview(ui, pane);

            // Then
            let grid = preview.grid();
            assert_eq!((grid.width(), grid.height()), (4, 2));
            assert_eq!(grid.history_size(), 0);
            assert_eq!(preview.mode(), expected_mode);
            assert_eq!(
                preview.cursor(),
                Point {
                    x: 3,
                    y: 1
                }
            );
            for (row, byte) in (*b"ab")
                .into_iter()
                .enumerate()
            {
                let cell = grid.view_cell(0, row as u32);
                assert_eq!(
                    cell.character
                        .as_bytes(),
                    &[byte]
                );
            }
        }
    }
}

//! Per-pane presentation state, stored by `PaneKey` in a `CoreState` companion table.
//! Consumers receive sampled facts or use their own narrow presentation ports.

use crate::emulator::screen::Screen;
use crate::kernel::PaneModeFacts;
use crate::kernel::cell::Cell;
use crate::kernel::colour::Colour;
use crate::kernel::style::StyleRange;
use crate::kernel::style_line::StyleLine;
use crate::kernel::theme::{ClientTheme, ColourComponent};
use crate::mux::window::PaneScrollbarMode;
use crate::mux::window::{WINDOW_PANE_COPY_MODE, WINDOW_PANE_NO_MODE, WINDOW_PANE_VIEW_MODE};
use crate::runtime::ModeInstance;
use crate::ui::mode::copy::CopyModeState;
use crate::ui::mode::descriptor::WindowModeDescriptor;
use crate::ui::mode::id::ModeId;
use crate::ui::mode::panes::WindowPanesFlags;
use crate::ui::mode::state::ModeState;
use crate::ui::mode::{ModeKind, WindowModeEntry};
use crate::ui::pane::editor_completion::EditorContinuation;
use crate::ui::pane::prompt::PanePrompt;
use crate::ui::prompt::Prompt;
use bstr::{BStr, BString};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Presentation state attached to a pane identity without owning or pinning its model.
pub struct PaneUi {
    /// Shared one-shot delivery slot; the editor file belongs to the process companion.
    editor_completion: Option<Rc<RefCell<Option<EditorContinuation>>>>,
    last_theme: ClientTheme,
    /// Colours a control client reported for this pane (`refresh-client -r`).
    control_bg: Option<Colour>,
    control_fg: Option<Colour>,
    sb_slider_y: u32,
    sb_slider_h: u32,
    border_gc: Option<Cell>,
    active_border_gc: Option<Cell>,
    border_status_line: StyleLine,
    mode_order: Vec<ModeId>,
    mode_entries: BTreeMap<ModeId, Box<WindowModeEntry>>,
    searchstr: Option<BString>,
    searchregex: bool,
    prompt: Option<Box<Prompt>>,
    prompt_data: Option<Rc<PanePrompt>>,
    prompt_cx: u32,
}

impl PaneUi {
    /// Theme and colour reports start unknown; geometry state belongs to the mux pane.
    pub(crate) fn new() -> Self {
        Self {
            editor_completion: None,
            last_theme: ClientTheme::THEME_UNKNOWN,
            control_bg: None,
            control_fg: None,
            sb_slider_y: 0,
            sb_slider_h: 0,
            border_gc: None,
            active_border_gc: None,
            border_status_line: StyleLine::default(),
            mode_order: Vec::new(),
            mode_entries: BTreeMap::new(),
            searchstr: None,
            searchregex: false,
            prompt: None,
            prompt_data: None,
            prompt_cx: 0,
        }
    }

    /// Detaches the shared one-shot slot so completion or cancellation runs outside this borrow.
    pub fn take_editor_completion(&mut self) -> Option<Rc<RefCell<Option<EditorContinuation>>>> {
        self.editor_completion
            .take()
    }

    /// Returns the replaced slot so continuation owners are released outside the UI borrow.
    pub fn install_editor_completion(
        &mut self,
        completion: Rc<RefCell<Option<EditorContinuation>>>,
    ) -> Option<Rc<RefCell<Option<EditorContinuation>>>> {
        self.editor_completion
            .replace(completion)
    }

    /// Last theme applied to this pane, initially `THEME_UNKNOWN`.
    pub(crate) fn last_theme(&self) -> ClientTheme {
        self.last_theme
    }

    /// Records the applied theme without issuing redraws or notifications.
    pub fn set_last_theme(&mut self, theme: ClientTheme) {
        self.last_theme = theme;
    }

    /// An unchanged theme leaves pending pane updates untouched at the caller.
    pub fn replace_last_theme(&mut self, theme: ClientTheme) -> bool {
        if theme == self.last_theme() {
            return false;
        }
        self.set_last_theme(theme);
        true
    }

    /// Last control-client report for one component; `None` means no reported value.
    pub fn control_colour(&self, component: ColourComponent) -> Option<Colour> {
        match component {
            ColourComponent::Foreground => self.control_fg,
            ColourComponent::Background => self.control_bg,
        }
    }

    /// Copies reported colours in background/foreground order, preserving absent reports.
    pub fn control_colours(&self) -> (Option<Colour>, Option<Colour>) {
        (self.control_bg, self.control_fg)
    }

    /// Commits both control reports; missing components clear their previous values.
    pub fn set_control_colours(&mut self, background: Option<Colour>, foreground: Option<Colour>) {
        self.control_bg = background;
        self.control_fg = foreground;
    }

    /// Borrows the remembered copy-mode search bytes and regex choice; no prior search yields `None`.
    pub fn search(&self) -> (Option<&BStr>, bool) {
        let text = self
            .searchstr
            .as_ref()
            .map(|text| BStr::new(text.as_slice()));
        (text, self.searchregex)
    }

    /// Owns the remembered copy-mode search bytes and policy; `None` forgets the text.
    pub fn set_search(&mut self, text: Option<BString>, regex: bool) {
        self.searchstr = text;
        self.searchregex = regex;
    }

    /// Borrows the installed prompt for a read that cannot reenter pane UI storage.
    pub(crate) fn prompt(&self) -> Option<&Prompt> {
        self.prompt
            .as_deref()
    }

    /// Whether input is currently routed through a pane prompt.
    pub fn has_prompt(&self) -> bool {
        self.prompt
            .is_some()
    }

    /// The cursor column of the pane prompt as last drawn.
    pub fn prompt_column(&self) -> u32 {
        self.prompt_cx
    }

    /// Records the prompt cursor's cell column after drawing.
    pub(crate) fn set_prompt_column(&mut self, column: u32) {
        self.prompt_cx = column;
    }

    /// Lends the installed prompt for non-reentrant mutation; callbacks require detaching its owner.
    pub(crate) fn prompt_mut(&mut self) -> Option<&mut Prompt> {
        self.prompt
            .as_deref_mut()
    }

    /// Borrows the installed prompt's shared identity, absent when no identity is installed.
    pub(crate) fn prompt_data(&self) -> Option<&Rc<PanePrompt>> {
        self.prompt_data
            .as_ref()
    }

    /// Installs a prompt with its shared identity, returning the prompt it replaces.
    pub(crate) fn install_prompt(&mut self, prompt: Box<Prompt>, data: Rc<PanePrompt>) -> Option<Box<Prompt>> {
        let replaced = self
            .prompt
            .replace(prompt);
        self.prompt_data = Some(data);
        replaced
    }

    /// Takes the prompt and its identity together; the identity is absent only for a prompt without one.
    pub fn take_prompt(&mut self) -> Option<(Box<Prompt>, Option<Rc<PanePrompt>>)> {
        let prompt = self
            .prompt
            .take()?;
        Some((
            prompt,
            self.prompt_data
                .take(),
        ))
    }

    /// The slider's top row and height from the last scrollbar draw.
    pub fn scrollbar_slider(&self) -> (u32, u32) {
        (self.sb_slider_y, self.sb_slider_h)
    }

    /// Caches the slider's top cell row and height for subsequent mouse hit testing.
    pub(crate) fn set_scrollbar_slider(&mut self, top: u32, height: u32) {
        self.sb_slider_y = top;
        self.sb_slider_h = height;
    }

    /// Lends cached border text and hit-test ranges for a non-reentrant draw update.
    pub fn border_status_line_mut(&mut self) -> &mut StyleLine {
        &mut self.border_status_line
    }

    /// Copies a range at the model-resolved column inside the border status text.
    pub(crate) fn border_range(&self, text_column: u32) -> Option<StyleRange> {
        self.border_status_line
            .ranges()
            .get_range(text_column)
            .copied()
    }

    /// The border cell cached for the active or inactive style, if computed since the last reset.
    pub(crate) fn cached_border_cell(&self, active: bool) -> Option<Cell> {
        if active { self.active_border_gc } else { self.border_gc }
    }

    /// Records one computed border style as valid until border-cache invalidation, leaving the other intact.
    pub(crate) fn cache_border_cell(&mut self, active: bool, cell: Cell) {
        if active {
            self.active_border_gc = Some(cell);
        } else {
            self.border_gc = Some(cell);
        }
    }

    /// Forgets both cached border cells so the next draw recomputes them.
    pub(crate) fn clear_border_cells(&mut self) {
        self.border_gc = None;
        self.active_border_gc = None;
    }

    /// Admission passed to mux immediately after the current stack entry changes, before callbacks run.
    pub(crate) fn scrollbar_mode(&self) -> PaneScrollbarMode {
        PaneScrollbarMode {
            hides: self
                .current_mode_descriptor()
                .is_some_and(|mode| {
                    mode.flags()
                        .contains(WindowPanesFlags::HIDE_SCROLLBARS)
                }),
            copy_or_view: matches!(self.mode(), WINDOW_PANE_COPY_MODE | WINDOW_PANE_VIEW_MODE),
        }
    }

    /// Samples the current owner; consumers carry facts rather than mode identities.
    /// Port of the mode query in `window_pane_get_pane_status()` and `window_pane_paste()`.
    pub(crate) fn mode_facts(&self) -> PaneModeFacts {
        let descriptor = self.current_mode_descriptor();
        PaneModeFacts {
            active: self
                .current_mode_id()
                .is_some(),
            hide_status: descriptor.is_some_and(|mode| {
                mode.flags()
                    .contains(WindowPanesFlags::HIDE_PANE_STATUS)
            }),
        }
    }

    /// Whether an initialized stacked mode supplies the visible screen instead of the pane base.
    pub(crate) fn has_mode_screen(&self) -> bool {
        self.visible_mode()
            .is_some()
    }

    /// Finds the first screen-bearing visible mode state in stack order, or `None` to use the base.
    /// Every stacked identity must have an owned entry; hidden/uninitialized entries contribute no screen.
    pub fn visible_mode(&self) -> Option<&ModeState> {
        self.mode_order
            .iter()
            .find_map(|id| {
                self.mode_entry(*id)
                    .visible_state()
            })
    }

    /// Current stack identity, including an initializing mode; `None` means the stack is empty.
    #[inline]
    pub fn current_mode_id(&self) -> Option<ModeId> {
        self.mode_order
            .first()
            .copied()
    }

    /// Reads the exact copy/view instance's viewport without entering mode dispatch.
    /// Missing entries or other mode kinds have no copy offset; copy/view state must already be installed.
    pub(crate) fn copy_mode_offset(&self, id: ModeId) -> Option<(u32, u32)> {
        let state = self.copy_mode_state(id)?;
        Some(
            state
                .borrow()
                .current_offset(),
        )
    }

    /// Retains the exact copy/view backing, not its display; release it before backing mutation or teardown.
    /// Missing entries or other mode kinds return `None`; copy/view state must already be installed.
    pub fn copy_mode_backing(&self, id: ModeId) -> Option<Rc<Screen>> {
        let state = self.copy_mode_state(id)?;
        Some(
            state
                .borrow()
                .backing_screen(),
        )
    }

    /// Resolves retained copy/view storage without callbacks or changing its dispatch lifetime.
    pub(in crate::ui) fn copy_mode_state(&self, id: ModeId) -> Option<Rc<RefCell<CopyModeState>>> {
        let entry = self.find_mode_entry(id)?;
        if !matches!(entry.kind(), ModeKind::Copy | ModeKind::View) {
            return None;
        }
        Some(
            entry
                .state()
                .state::<CopyModeState>(),
        )
    }

    /// How many modes are stacked on this pane.
    pub(crate) fn mode_count(&self) -> usize {
        self.mode_order
            .len()
    }

    /// The descriptor of the active mode, which identifies its kind.
    pub fn current_mode_descriptor(&self) -> Option<&'static WindowModeDescriptor> {
        let id = self.current_mode_id()?;
        Some(self.mode_entries[&id].descriptor())
    }

    /// Resolves a deadline instance only among currently stacked modes; removed instances return `None`.
    pub fn mode_id(&self, instance: ModeInstance) -> Option<ModeId> {
        self.mode_order
            .iter()
            .copied()
            .find(|id| id.instance() == instance)
    }

    /// Borrows required dispatch storage, which may outlive stack membership.
    ///
    /// # Panics
    /// Panics if `id` has no retained entry in this pane.
    pub fn mode_entry(&self, id: ModeId) -> &WindowModeEntry {
        &self.mode_entries[&id]
    }

    /// Owns a fresh mode entry and inserts its identity at a valid stack index before initialization callbacks.
    /// The entry's identity must be unique for this pane; mode initialization/notifications run separately.
    pub(crate) fn insert_mode_entry(&mut self, index: usize, entry: Box<WindowModeEntry>) -> ModeId {
        let id = entry.id();
        let _ = self
            .mode_entries
            .insert(id, entry);
        self.mode_order
            .insert(index, id);
        id
    }

    /// Makes a stacked mode current without disturbing the relative order of the others.
    ///
    /// # Panics
    /// Panics if `index` is outside the stack.
    pub(crate) fn move_mode_to_front(&mut self, index: usize) -> ModeId {
        self.mode_order[..=index].rotate_right(1);
        self.mode_order[0]
    }

    /// Unstacks a mode while retaining its entry for in-flight dispatch and teardown.
    ///
    /// # Panics
    /// Panics if `index` is outside the stack.
    pub fn remove_mode_from_stack(&mut self, index: usize) -> ModeId {
        self.mode_order
            .remove(index)
    }

    /// Transfers a required entry after stack removal so release callbacks/drop can run outside pane borrows.
    pub(crate) fn take_mode_entry(&mut self, id: ModeId) -> Box<WindowModeEntry> {
        self.mode_entries
            .remove(&id)
            .expect("registered mode entry disappeared")
    }

    /// Looks up retained dispatch storage without requiring the identity to remain stacked.
    pub(crate) fn find_mode_entry(&self, id: ModeId) -> Option<&WindowModeEntry> {
        self.mode_entries
            .get(&id)
            .map(|entry| &**entry)
    }

    /// Lends retained entry storage for mutation; callers must release it before invoking callbacks.
    pub(crate) fn mode_entry_mut(&mut self, id: ModeId) -> Option<&mut WindowModeEntry> {
        self.mode_entries
            .get_mut(&id)
            .map(|entry| &mut **entry)
    }

    /// Mode identities in stack order, current first.
    pub fn mode_ids(&self) -> &[ModeId] {
        &self.mode_order
    }

    /// Classifies the current typed kind as copy, view or another mode.
    /// Port of `window_pane_mode()`; no mode and other mode kinds both return `WINDOW_PANE_NO_MODE`.
    pub(crate) fn mode(&self) -> i32 {
        match self
            .current_mode_descriptor()
            .map(WindowModeDescriptor::kind)
        {
            Some(ModeKind::Copy) => WINDOW_PANE_COPY_MODE,
            Some(ModeKind::View) => WINDOW_PANE_VIEW_MODE,
            _ => WINDOW_PANE_NO_MODE,
        }
    }

    /// Forgets the prompt identity only if it is still `data` (a newer prompt may have replaced it).
    pub(crate) fn forget_prompt_data(&mut self, data: &Rc<PanePrompt>) {
        if self
            .prompt_data
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, data))
        {
            self.prompt_data = None;
        }
    }
}

#[cfg(test)]
mod tests {
    mod appearance {
        use super::super::PaneUi;
        use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
        use crate::kernel::colour::Colour;
        use crate::kernel::style_line::StyleLine;

        #[test]
        fn look_defaults_match_the_former_empty_pane() {
            let mut ui = PaneUi::new();
            assert_eq!(ui.scrollbar_slider(), (0, 0));
            assert_eq!(ui.cached_border_cell(false), None);
            assert_eq!(ui.cached_border_cell(true), None);
            assert_eq!(
                ui.border_status_line_mut()
                    .expanded(),
                None
            );
            assert_eq!(ui.border_range(0), None);
        }

        /// Drawn slider geometry stays presentation-owned, independent of the model's visibility latch.
        #[test]
        fn scrollbar_slider_round_trip() {
            let mut ui = PaneUi::new();
            ui.set_scrollbar_slider(7, 12);
            assert_eq!(ui.scrollbar_slider(), (7, 12));
        }

        /// Separate active and inactive borders survive independent updates and reset together.
        #[test]
        fn border_caches_are_independent_and_reset_together() {
            let mut ui = PaneUi::new();
            let inactive = Cell {
                foreground: Colour::Palette(2),
                ..Cell::default()
            };
            let active = Cell {
                foreground: Colour::Palette(3),
                ..Cell::default()
            };
            assert_eq!(ui.cached_border_cell(false), None);
            assert_eq!(ui.cached_border_cell(true), None);
            ui.cache_border_cell(false, inactive);
            assert_eq!(ui.cached_border_cell(false), Some(inactive));
            assert_eq!(ui.cached_border_cell(true), None);
            ui.cache_border_cell(true, active);
            assert_eq!(ui.cached_border_cell(false), Some(inactive));
            assert_eq!(ui.cached_border_cell(true), Some(active));
            ui.clear_border_cells();
            assert_eq!(ui.cached_border_cell(false), None);
            assert_eq!(ui.cached_border_cell(true), None);
        }

        /// Model geometry resolves the inset; UI ranges retain half-open boundaries, bytes and ownership.
        #[test]
        fn border_ranges_preserve_geometry_and_text_boundaries() {
            use crate::emulator::screen::Screen;
            use crate::emulator::screen_write::ScreenWriter;
            use crate::emulator::test_support::input::PaneFixture;
            use crate::format::{FormatDrawInputs, format_draw};
            use crate::kernel::geometry::Point;
            use crate::kernel::style::RangeType;
            use crate::kernel::style_line::StyleRanges;
            use crate::mux::window::PaneStatus;
            use crate::ui::redraw::window_pane_status_get_range;
            use bstr::BString;

            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let presentation = core.ui_borrow();
            let key = fixture.pane();
            let text = BString::from("#[range=left]abc#[norange]def");
            let address = text.as_ptr();
            let mut ranges = StyleRanges::default();
            let mut screen = Screen::default();
            screen.init(presentation.screen_resources(), 8, 1, 0);
            presentation.with_writer(|borrow| {
                let mut writer = ScreenWriter::start(borrow, &mut screen);
                format_draw(
                    &FormatDrawInputs {
                        style_links: core
                            .format_borrow()
                            .style_links(),
                        screen_resources: presentation.screen_resources(),
                    },
                    &mut writer,
                    &GRID_DEFAULT_CELL,
                    8,
                    &text,
                    Some(&mut ranges),
                    false,
                );
                writer.finish();
            });
            let mut ui = PaneUi::new();
            *ui.border_status_line_mut() = StyleLine::new(text, ranges);
            assert_eq!(
                ui.border_status_line_mut()
                    .expanded()
                    .unwrap()
                    .as_ptr(),
                address
            );
            let range = ui
                .border_range(0)
                .unwrap();
            assert_eq!((range.range_type, range.start, range.end), (RangeType::Left, 0, 3));
            assert_eq!(ui.border_range(2), Some(range));
            assert_eq!(ui.border_range(3), None);
            assert_eq!(ui.border_range(u32::MAX), None);
            let line = std::mem::take(ui.border_status_line_mut());
            presentation.with_pane_ui_mut(key, |ui| *ui.border_status_line_mut() = line);
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    pane.set_position(Point {
                        x: 4,
                        y: 5,
                    });
                    assert_eq!(pane.status_text_column(6, 4, PaneStatus::Top), Some(0));
                    assert_eq!(pane.status_text_column(3, 4, PaneStatus::Top), Some(u32::MAX - 2));
                    assert_eq!(pane.status_text_column(6, 5, PaneStatus::Top), None);
                    let window = pane
                        .window_key()
                        .unwrap();
                    registry
                        .window_mut(window)
                        .unwrap()
                        .options_mut()
                        .set_number(b"pane-border-status", 1);
                });
            assert_eq!(window_pane_status_get_range(presentation, Some(key), 6, 4), Some(range));
            assert_eq!(window_pane_status_get_range(presentation, Some(key), 8, 4), Some(range));
            assert_eq!(window_pane_status_get_range(presentation, Some(key), 9, 4), None);
            assert_eq!(window_pane_status_get_range(presentation, Some(key), 6, 5), None);
            screen.free();
        }
    }

    mod modes {
        use super::super::PaneUi;
        use crate::emulator::screen::{CursorStyle, Screen};
        use crate::emulator::test_support::input::PaneFixture;
        use crate::mux::window::{Pane, test_support::TEST_MODE_DESCRIPTOR, test_support::TestMode};
        use crate::runtime::ModeInstance;
        use crate::ui::mode::WindowModeEntry;
        use crate::ui::mode::id::ModeId;
        use crate::ui::mode::state::ModeState;

        fn insert(ui: &mut PaneUi, pane: &Pane, instance: ModeInstance) -> ModeId {
            let entry = WindowModeEntry::new(pane, None, TEST_MODE_DESCRIPTOR.descriptor(), instance);
            ui.insert_mode_entry(0, entry)
        }

        /// Exact copy/view reads share the backing and work under a shared UI borrow, even below another kind.
        #[test]
        fn copy_queries_keep_exact_backing_identity_without_dispatch() {
            use crate::language::Args;
            use crate::ui::mode::copy::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};
            use std::rc::Rc;

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let presentation = core.ui_borrow();
            let pane = fixture.pane();
            for descriptor in [&WINDOW_COPY_MODE, &WINDOW_VIEW_MODE] {
                let mut arguments = Args::default();
                assert!(
                    crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                        pane,
                        Some(pane),
                        descriptor,
                        None,
                        None,
                        Some(&mut arguments),
                    )
                );
                let id = presentation
                    .with_pane_ui(pane, |ui| {
                        ui.current_mode_id()
                            .unwrap()
                    })
                    .unwrap();
                let backing = presentation
                    .with_pane_ui(pane, |ui| {
                        assert_eq!(ui.copy_mode_offset(id), Some((0, 0)));
                        let backing = ui
                            .copy_mode_backing(id)
                            .unwrap();
                        let display = ui
                            .visible_mode()
                            .unwrap()
                            .with_screen(std::ptr::from_ref);
                        assert_ne!(Rc::as_ptr(&backing), display, "backing must not be the visible display");
                        backing
                    })
                    .unwrap();
                let other = core
                    .mux_borrow()
                    .with_registry(|registry| {
                        presentation
                            .with_pane_ui_mut(pane, |ui| {
                                insert(
                                    ui,
                                    registry
                                        .pane(pane)
                                        .unwrap(),
                                    presentation.new_mode_instance(),
                                )
                            })
                            .unwrap()
                    });
                presentation.with_pane_ui(pane, |ui| {
                    assert_eq!(ui.current_mode_id(), Some(other));
                    assert_eq!(ui.copy_mode_offset(other), None);
                    assert!(
                        ui.copy_mode_backing(other)
                            .is_none()
                    );
                    assert!(Rc::ptr_eq(
                        &backing,
                        &ui.copy_mode_backing(id)
                            .unwrap()
                    ));
                });
                presentation.with_pane_ui_mut(pane, |ui| {
                    assert_eq!(ui.remove_mode_from_stack(0), other);
                    drop(ui.take_mode_entry(other));
                });
                drop(backing);
                crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
                presentation.with_pane_ui(pane, |ui| {
                    assert_eq!(ui.copy_mode_offset(id), None);
                    assert!(
                        ui.copy_mode_backing(id)
                            .is_none()
                    );
                });
            }
        }

        /// Stack membership and retained dispatch storage have distinct lifetimes.
        #[test]
        fn stack_order_and_removed_instance_storage_remain_distinct() {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let mut ui = PaneUi::new();
            assert_eq!(ui.current_mode_id(), None);
            assert_eq!(ui.mode_count(), 0);
            let first = core
                .mux_borrow()
                .with_registry(|registry| {
                    insert(
                        &mut ui,
                        registry
                            .pane(pane)
                            .unwrap(),
                        core.ui_borrow()
                            .new_mode_instance(),
                    )
                });
            let second = core
                .mux_borrow()
                .with_registry(|registry| {
                    insert(
                        &mut ui,
                        registry
                            .pane(pane)
                            .unwrap(),
                        core.ui_borrow()
                            .new_mode_instance(),
                    )
                });
            assert_eq!(ui.mode_ids(), &[second, first]);
            assert_eq!(ui.move_mode_to_front(1), first);
            assert_eq!(ui.mode_ids(), &[first, second]);
            assert_eq!(ui.mode_id(first.instance()), Some(first));
            assert_eq!(ui.remove_mode_from_stack(0), first);
            assert_eq!(ui.mode_id(first.instance()), None);
            assert!(
                ui.find_mode_entry(first)
                    .is_some()
            );
            assert_eq!(ui.current_mode_id(), Some(second));
            drop(ui.take_mode_entry(first));
            assert!(
                ui.find_mode_entry(first)
                    .is_none()
            );
            assert_eq!(ui.mode_count(), 1);
        }

        /// An uninitialized top is current immediately, but the initialized screen below stays visible.
        #[test]
        fn visible_owner_follows_initialized_stack_entries_without_copying() {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let mut ui = PaneUi::new();
            assert!(!ui.has_mode_screen());
            let previous = core
                .mux_borrow()
                .with_registry(|registry| {
                    insert(
                        &mut ui,
                        registry
                            .pane(pane)
                            .unwrap(),
                        core.ui_borrow()
                            .new_mode_instance(),
                    )
                });
            let mut screen = Screen::default();
            screen.set_cursor_style(CursorStyle::Bar);
            let (state, _) = ModeState::new(TestMode::new(Some(Box::new(screen))), false);
            let entry = ui
                .mode_entry_mut(previous)
                .unwrap();
            entry.install_state(state);
            entry.finish_initialization();
            let current = core
                .mux_borrow()
                .with_registry(|registry| {
                    insert(
                        &mut ui,
                        registry
                            .pane(pane)
                            .unwrap(),
                        core.ui_borrow()
                            .new_mode_instance(),
                    )
                });
            assert_eq!(ui.current_mode_id(), Some(current));
            assert!(ui.has_mode_screen());
            assert_eq!(
                ui.visible_mode()
                    .unwrap()
                    .with_screen(Screen::cursor_style),
                CursorStyle::Bar
            );
            assert_eq!(ui.remove_mode_from_stack(0), current);
            drop(ui.take_mode_entry(current));
            assert_eq!(ui.remove_mode_from_stack(0), previous);
            let entry = ui.take_mode_entry(previous);
            assert!(!ui.has_mode_screen());
            assert_eq!(
                entry
                    .visible_state()
                    .unwrap()
                    .with_screen(Screen::cursor_style),
                CursorStyle::Bar
            );
        }
    }

    use super::PaneUi;
    use crate::kernel::colour::Colour;
    use crate::kernel::theme::{ClientTheme, ColourComponent};
    use bstr::{BStr, BString};

    #[test]
    fn defaults_match_new_pane_presentation_state() {
        let ui = PaneUi::new();
        assert_eq!(ui.last_theme(), ClientTheme::THEME_UNKNOWN);
        assert_eq!(ui.control_colours(), (None, None));
        assert_eq!(ui.control_colour(ColourComponent::Foreground), None);
        assert_eq!(ui.control_colour(ColourComponent::Background), None);
        assert_eq!(ui.search(), (None, false));
        assert!(!ui.has_prompt());
        assert!(
            ui.prompt()
                .is_none()
        );
        assert!(
            ui.prompt_data()
                .is_none()
        );
        assert_eq!(ui.prompt_column(), 0);
    }

    /// Taking the completion slot preserves its allocation and leaves cancellation shared with the handle.
    #[test]
    fn editor_completion_transfers_the_existing_shared_slot_once() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let mut ui = PaneUi::new();
        assert!(
            ui.take_editor_completion()
                .is_none()
        );
        let completion = Rc::new(RefCell::new(None));
        let slot = Rc::as_ptr(&completion);
        assert!(
            ui.install_editor_completion(completion)
                .is_none()
        );
        let completion = ui
            .take_editor_completion()
            .unwrap();
        assert_eq!(Rc::as_ptr(&completion), slot);
        assert!(
            ui.take_editor_completion()
                .is_none()
        );
    }

    #[test]
    fn colour_components_and_theme_changes_round_trip() {
        let mut ui = PaneUi::new();
        ui.set_control_colours(Some(Colour::Terminal), Some(Colour::Default));
        assert_eq!(ui.control_colours(), (Some(Colour::Terminal), Some(Colour::Default)));
        assert_eq!(ui.control_colour(ColourComponent::Foreground), Some(Colour::Default));
        assert_eq!(ui.control_colour(ColourComponent::Background), Some(Colour::Terminal));
        assert!(!ui.replace_last_theme(ClientTheme::THEME_UNKNOWN));
        assert!(ui.replace_last_theme(ClientTheme::THEME_LIGHT));
        assert!(!ui.replace_last_theme(ClientTheme::THEME_LIGHT));
        assert_eq!(ui.last_theme(), ClientTheme::THEME_LIGHT);
        ui.set_last_theme(ClientTheme::THEME_DARK);
        assert_eq!(ui.last_theme(), ClientTheme::THEME_DARK);
    }

    /// Given remembered raw search bytes, when regex mode changes or text clears, then both values round-trip.
    #[test]
    fn remembered_search_keeps_bytes_and_regex_policy() {
        let mut ui = PaneUi::new();
        assert_eq!(ui.search(), (None, false));
        for regex in [false, true] {
            ui.set_search(Some(BString::from(b"a\xff".as_slice())), regex);
            assert_eq!(ui.search(), (Some(BStr::new(b"a\xff")), regex));
        }
        ui.set_search(None, false);
        assert_eq!(ui.search(), (None, false));
    }

    /// Prompt ownership moves without changing identity, and stale cleanup cannot forget a replacement.
    #[test]
    fn prompt_identity_ownership_and_draw_column_round_trip() {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::ui::pane::prompt::PanePrompt;
        use crate::ui::prompt::options::PromptOptions;
        use crate::ui::prompt::{Prompt, PromptKind};
        use std::rc::Rc;

        let fixture = PaneFixture::new(0);
        let core = fixture.core();
        let mut ui = PaneUi::new();
        let prompt = Prompt::new(
            core.ui_borrow()
                .prompt(),
            PromptOptions {
                continuation: Some(crate::app::test_support::inert_prompt_continuation()),
                ..Default::default()
            },
        );
        let original = std::ptr::from_ref(prompt.as_ref());
        let data = Rc::new(PanePrompt::new(None, PromptKind::default()));
        assert!(
            ui.install_prompt(prompt, Rc::clone(&data))
                .is_none()
        );
        assert_eq!(
            std::ptr::from_ref(
                ui.prompt()
                    .unwrap()
            ),
            original
        );
        assert!(
            ui.prompt_mut()
                .is_some()
        );
        assert!(Rc::ptr_eq(
            ui.prompt_data()
                .unwrap(),
            &data
        ));
        ui.set_prompt_column(17);
        assert_eq!(ui.prompt_column(), 17);

        let replacement_data = Rc::new(PanePrompt::new(None, PromptKind::default()));
        let replacement = Prompt::new(
            core.ui_borrow()
                .prompt(),
            PromptOptions {
                continuation: Some(crate::app::test_support::inert_prompt_continuation()),
                ..Default::default()
            },
        );
        let replaced = ui.install_prompt(replacement, Rc::clone(&replacement_data));
        assert_eq!(
            std::ptr::from_ref(
                replaced
                    .as_deref()
                    .unwrap()
            ),
            original
        );
        ui.forget_prompt_data(&data);
        assert!(Rc::ptr_eq(
            ui.prompt_data()
                .unwrap(),
            &replacement_data
        ));
        let (prompt, identity) = ui
            .take_prompt()
            .unwrap();
        assert!(!ui.has_prompt());
        assert!(
            ui.prompt_data()
                .is_none()
        );
        assert!(Rc::ptr_eq(
            identity
                .as_ref()
                .unwrap(),
            &replacement_data
        ));
        assert_eq!(ui.prompt_column(), 17);
        drop((replaced, prompt, identity));
        assert!(
            ui.take_prompt()
                .is_none()
        );
    }
}

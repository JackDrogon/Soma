use std::cell::RefCell;
use std::cmp::Ordering;
use std::ffi::CString;
use std::rc::Rc;

use bstr::{BStr, BString};

use crate::emulator::screen::Screen;
use crate::emulator::{PaneScreenStore, PaneScreens};
use crate::format::pane_presentation_access::PaneModeValue;
use crate::format::{FormatTree, PaneModeKind, PaneModeSummary, PanePresentationAccess};
use crate::kernel::model_key::PaneKey;
use crate::kernel::{CompanionSlots, PaneModeFacts};
use crate::mux::ModelRegistry;
use crate::mux::mux_state::MuxState;
use crate::mux::options::OptionView;
use crate::mux::window::{WINDOW_PANE_COPY_MODE, WINDOW_PANE_VIEW_MODE};
use crate::ui::mode::copy::{
    CopyModeState, pane_mode_value, window_copy_get_hyperlink, window_copy_get_line, window_copy_get_word,
};
use crate::ui::pane::{PaneUi, VisibleScreens, with_pane_screen};

/// Role-owned pane presentation companions, dropped after process and model owners but before parsers.
pub struct PaneUiState {
    records: RefCell<CompanionSlots<PaneKey, PaneUi>>,
}

impl PaneUiState {
    /// Creates empty pane companions without borrowing models or allocating per-pane state.
    pub fn new() -> Self {
        Self {
            records: RefCell::new(CompanionSlots::default()),
        }
    }

    /// Registers presentation before screen initialization and scrollbar-style expansion.
    pub fn register(&self, key: PaneKey) {
        let mut records = self
            .records
            .borrow_mut();
        records
            .register(key, PaneUi::new())
            .expect("pane ui record already registered");
    }

    /// Transfers pane presentation for ordered teardown outside the store borrow.
    pub fn take(&self, key: PaneKey) -> Option<PaneUi> {
        self.records
            .borrow_mut()
            .take(key)
    }

    /// Lends the companion cell without carrying its borrow across callbacks or owner destruction.
    pub fn records(&self) -> &RefCell<CompanionSlots<PaneKey, PaneUi>> {
        &self.records
    }

    /// Rejects hidden nested reads before acquiring presentation companions.
    pub(crate) fn assert_unborrowed(&self) {
        debug_assert!(
            self.records
                .try_borrow_mut()
                .is_ok(),
            "nested pane ui access"
        );
    }

    /// Retains the current copy/view state after ending the companion borrow, without mode dispatch.
    pub(in crate::ui) fn copy_mode_state(&self, pane: PaneKey) -> Option<Rc<RefCell<CopyModeState>>> {
        self.assert_unborrowed();
        let records = self
            .records
            .borrow();
        let ui = records.get(pane)?;
        ui.copy_mode_state(ui.current_mode_id()?)
    }
}

impl PanePresentationAccess for PaneUiState {
    fn pane_mode_facts(&self, models: &ModelRegistry, pane: PaneKey) -> Option<PaneModeFacts> {
        models.pane(pane)?;
        self.assert_unborrowed();
        Some(
            self.records
                .borrow()
                .get(pane)
                .map_or(PaneModeFacts::default(), PaneUi::mode_facts),
        )
    }

    fn visit_visible_pane_screen(
        &self,
        mux: &MuxState,
        screens: &PaneScreenStore,
        pane: PaneKey,
        read: &mut dyn FnMut(&Screen),
    ) {
        VisibleScreens::new(mux, self, screens).visit(pane, read);
    }

    fn pane_mode_summary(&self, models: &ModelRegistry, pane: PaneKey) -> Option<PaneModeSummary> {
        models.pane(pane)?;
        self.assert_unborrowed();
        let records = self
            .records
            .borrow();
        let Some(ui) = records.get(pane) else {
            return Some(PaneModeSummary {
                count: 0,
                kind: PaneModeKind::Other,
                name: None,
            });
        };
        Some(PaneModeSummary {
            count: ui.mode_count(),
            kind: match ui.mode() {
                WINDOW_PANE_COPY_MODE => PaneModeKind::Copy,
                WINDOW_PANE_VIEW_MODE => PaneModeKind::View,
                _ => PaneModeKind::Other,
            },
            name: ui
                .current_mode_descriptor()
                .map(|mode| mode.name()),
        })
    }

    fn pane_mode_value(&self, pane: PaneKey, value: PaneModeValue, options: OptionView<'_>) -> Option<BString> {
        let state = self.copy_mode_state(pane)?;
        pane_mode_value(&state.borrow(), value, options)
    }

    fn copy_word(&self, pane: PaneKey, separators: &[u8], x: u32, y: u32) -> Option<CString> {
        let state = self.copy_mode_state(pane)?;
        window_copy_get_word(&state.borrow(), separators, x, y)
    }

    fn copy_line(&self, pane: PaneKey, y: u32) -> Option<CString> {
        let state = self.copy_mode_state(pane)?;
        window_copy_get_line(&state.borrow(), y)
    }

    fn copy_hyperlink(&self, pane: PaneKey, x: u32, y: u32) -> Option<CString> {
        let state = self.copy_mode_state(pane)?;
        window_copy_get_hyperlink(&state.borrow(), x, y)
    }

    fn add_pane_mode_defaults(
        &self,
        pane: PaneKey,
        options: OptionView<'_>,
        start_time_seconds: i64,
        tree: &mut FormatTree,
    ) {
        // Step 1: sample the current kind, including a mode whose initializer is still running.
        let kind = {
            self.assert_unborrowed();
            let records = self
                .records
                .borrow();
            records
                .get(pane)
                .and_then(PaneUi::current_mode_descriptor)
                .map(|mode| mode.kind())
        };
        // Step 2: end the companion borrow before defaults can reenter formatting or storage.
        if let Some(kind) = kind {
            kind.formats(self, pane, options, start_time_seconds, tree);
        }
    }

    fn compare_pane_titles(
        &self,
        screens: &CompanionSlots<PaneKey, PaneScreens>,
        left: PaneKey,
        right: PaneKey,
    ) -> Ordering {
        self.assert_unborrowed();
        let records = self
            .records
            .borrow();
        with_pane_screen(records.get(left), screens.get(left), |left| {
            with_pane_screen(records.get(right), screens.get(right), |right| {
                left.title()
                    .cmp(right.title())
            })
        })
    }

    fn with_pane_search(&self, pane: PaneKey, read: &mut dyn FnMut(Option<&BStr>, bool)) {
        self.assert_unborrowed();
        let records = self
            .records
            .borrow();
        let (text, regex) = records
            .get(pane)
            .map_or((None, false), PaneUi::search);
        read(text, regex);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::{CoreState, test_support::test_core};
    use crate::format::{FormatFlags, FormatTag};
    use crate::kernel::geometry::Size;
    use crate::kernel::slots::GenerationalKey;
    use crate::mux::window::{Pane, test_support};
    use crate::ui::mode::copy::WINDOW_VIEW_MODE;
    use crate::ui::mode::descriptor::WindowModeDescriptor;
    use crate::ui::mode::descriptor::probe::{ModeFixture, ModeFormatContext};
    use crate::ui::mode::id::ModeId;
    use crate::ui::mode::panes::WindowPanesFlags;
    use crate::ui::mode::{ModeCtx, Modes, WindowModeEntry};

    fn free(context: &mut ModeCtx<'_>, (): ()) {
        let input = context.input();
        assert_eq!(
            input
                .formats()
                .pane_mode_facts(context.pane_key()),
            Some(PaneModeFacts::default())
        );
        context
            .ui()
            .mux()
            .with_registry_mut(|_| ());
    }

    fn formats(context: &ModeFormatContext<'_>, tree: &mut FormatTree) {
        let borrow = tree.borrow();
        assert!(
            borrow
                .pane_mode_facts(context.pane())
                .unwrap()
                .active
        );
        let mux = borrow.mux();
        drop(
            mux.mux()
                .registry()
                .borrow_mut(),
        );
        drop(
            context
                .panes()
                .records()
                .borrow_mut(),
        );
        tree.add(b"mode-port-witness", |value| value.bytes(b"borrow-ended"));
    }

    static MODE: ModeFixture = {
        let mut mode = ModeFixture::new(&MODE, c"port-mode", WindowPanesFlags::HIDE_PANE_STATUS, free);
        mode.set_formats(Some(formats));
        mode
    };

    fn insert_mode(core: &CoreState, key: PaneKey, descriptor: &'static WindowModeDescriptor) -> ModeId {
        let instance = core
            .ui_borrow()
            .new_mode_instance();
        let entry = core
            .mux_borrow()
            .with_registry(|registry| {
                WindowModeEntry::new(
                    registry
                        .pane(key)
                        .unwrap(),
                    None,
                    descriptor,
                    instance,
                )
            });
        core.ui_borrow()
            .with_pane_ui_mut(key, |ui| ui.insert_mode_entry(0, entry))
            .unwrap()
    }

    #[test]
    fn mode_facts_and_summary_preserve_empty_fixtures_and_current_descriptor() {
        let core = test_core();
        let ui = core.ui_borrow();
        let borrow = core.format_borrow();
        let unregistered = core
            .mux_borrow()
            .with_registry_mut(|registry| registry.insert_pane(Box::new(Pane::empty())));
        assert_eq!(ui.with_pane_ui(unregistered, |_| ()), None);
        assert_eq!(borrow.pane_mode_facts(unregistered), Some(PaneModeFacts::default()));
        assert_eq!(
            borrow.pane_mode_summary(unregistered),
            Some(PaneModeSummary {
                count: 0,
                kind: PaneModeKind::Other,
                name: None,
            })
        );
        let registered = test_support::pane(&core, Size::default());
        assert_eq!(borrow.pane_mode_facts(registered), Some(PaneModeFacts::default()));
        insert_mode(&core, registered, MODE.descriptor());
        assert_eq!(
            borrow.pane_mode_facts(registered),
            Some(PaneModeFacts {
                active: true,
                hide_status: true
            })
        );
        assert_eq!(
            borrow.pane_mode_summary(registered),
            Some(PaneModeSummary {
                count: 1,
                kind: PaneModeKind::Other,
                name: Some(c"port-mode"),
            })
        );
        insert_mode(&core, registered, &WINDOW_VIEW_MODE);
        assert_eq!(
            borrow.pane_mode_facts(registered),
            Some(PaneModeFacts {
                active: true,
                hide_status: false
            })
        );
        assert_eq!(
            borrow.pane_mode_summary(registered),
            Some(PaneModeSummary {
                count: 2,
                kind: PaneModeKind::View,
                name: Some(c"view-mode"),
            })
        );
        assert!(Modes::new(ui).is_current(registered, &WINDOW_VIEW_MODE));
        assert!(!Modes::new(ui).is_current(registered, MODE.descriptor()));
        assert_eq!(Modes::new(ui).with_current(unregistered, |_| ()), None);
    }

    #[test]
    fn visible_screen_ports_choose_initialized_mode_then_return_to_base() {
        let core = test_core();
        let server = core.server_borrow();
        let pane = test_support::pane(&core, Size::default());
        core.mux_borrow()
            .with_registry_and_screens_mut(|_, screens| {
                screens
                    .get_mut(pane)
                    .unwrap()
                    .base_mut()
                    .set_cursor_x(1)
            });
        assert_eq!(
            server
                .visible_screens()
                .read(pane, Screen::cursor_x),
            Some(1)
        );
        let mut screen = Screen::default();
        screen.set_cursor_x(7);
        test_support::install_mode_screen(&core, pane, screen);
        let pending = insert_mode(&core, pane, MODE.descriptor());
        assert!(
            core.ui_borrow()
                .pane_mode_active(pane)
        );
        assert_eq!(
            server
                .visible_screens()
                .read(pane, Screen::cursor_x),
            Some(7)
        );
        server
            .visible_screens()
            .write(pane, |screen| screen.set_cursor_x(8));
        assert_eq!(
            server
                .visible_screens()
                .read(pane, Screen::cursor_x),
            Some(8)
        );
        core.ui_borrow()
            .with_pane_ui_mut(pane, |ui| {
                assert_eq!(ui.remove_mode_from_stack(0), pending);
                ui.take_mode_entry(pending)
            });
        crate::server::window_lifecycle::free_pane_modes(server, pane);
        assert_eq!(
            server
                .visible_screens()
                .read(pane, Screen::cursor_x),
            Some(1)
        );
    }

    #[test]
    fn mode_defaults_and_free_callbacks_run_after_storage_borrows_end() {
        let core = test_core();
        let pane = test_support::pane(&core, Size::default());
        insert_mode(&core, pane, MODE.descriptor());
        let mut tree = FormatTree::new(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty());
        tree.add_pane_mode_defaults(pane);
        assert_eq!(tree.expand(b"#{mode-port-witness}"), b"borrow-ended");
        crate::server::window_lifecycle::free_pane_modes(core.server_borrow(), pane);
        assert_eq!(
            core.format_borrow()
                .pane_mode_facts(pane),
            Some(PaneModeFacts::default())
        );
    }

    #[test]
    fn format_search_port_keeps_raw_bytes_and_regex_without_copying() {
        let core = CoreState::new();
        let ui = core.ui_borrow();
        let key = PaneKey::from_parts(1, 1).unwrap();
        ui.panes()
            .register(key);
        let text = BString::from(b"a\xff".as_slice());
        let address = text.as_ptr();
        ui.with_pane_ui_mut(key, |ui| ui.set_search(Some(text), true));
        let access = core
            .format_borrow()
            .presentation();
        let mut calls = 0;
        access.with_pane_search(key, &mut |text, regex| {
            calls += 1;
            assert_eq!(text, Some(BStr::new(b"a\xff")));
            assert_eq!(
                text.unwrap()
                    .as_ptr(),
                address
            );
            assert!(regex);
        });
        assert_eq!(calls, 1);
        ui.with_pane_ui_mut(key, |ui| ui.set_search(None, false));
        access.with_pane_search(key, &mut |text, regex| {
            calls += 1;
            assert_eq!((text, regex), (None, false));
        });
        assert_eq!(calls, 2);
    }

    #[test]
    fn presentation_queries_do_not_read_a_reused_generation() {
        let core = CoreState::new();
        let ui = core.ui_borrow();
        let old = PaneKey::from_parts(1, 1).unwrap();
        let next = PaneKey::from_parts(1, 2).unwrap();
        ui.panes()
            .register(old);
        drop(
            ui.panes()
                .take(old),
        );
        ui.panes()
            .register(next);
        ui.with_pane_ui_mut(next, |ui| ui.set_search(Some(b"new-generation".into()), true));
        let borrow = core.format_borrow();
        assert_eq!(borrow.pane_mode_facts(old), None);
        assert_eq!(borrow.pane_mode_summary(old), None);
        let mut calls = 0;
        borrow
            .presentation()
            .with_pane_search(old, &mut |text, regex| {
                calls += 1;
                assert_eq!((text, regex), (None, false));
            });
        assert_eq!(calls, 1);
        borrow
            .presentation()
            .with_pane_search(next, &mut |text, regex| {
                assert_eq!(text, Some(BStr::new(b"new-generation")));
                assert!(regex);
            });
    }
}

use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

use bstr::{BStr, BString};
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::pane_screens::PaneScreens;
use soma_emulator::screen::screen::Screen;
use soma_format::format_tree::FormatTree;
use soma_format::pane_presentation_access::{
    PaneModeKind, PaneModeSummary, PaneModeValue, PanePresentationAccess,
};
use soma_kernel::model_key::PaneKey;
use soma_kernel::pane_mode_facts::PaneModeFacts;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::mux_state::MuxState;
use soma_mux::options::option_view::OptionView;
use soma_mux::window::{WINDOW_PANE_COPY_MODE, WINDOW_PANE_VIEW_MODE};
use soma_slots::companion_slots::CompanionSlots;

use crate::mode::copy::copy_mode_state::CopyModeState;
use crate::mode::copy::copy_render_state::{
    pane_mode_value, window_copy_get_hyperlink, window_copy_get_line, window_copy_get_word,
};
use crate::pane::pane_ui::PaneUi;
use crate::pane::visible_screen::{VisibleScreens, with_pane_screen};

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
    pub(crate) fn copy_mode_state(&self, pane: PaneKey) -> Option<Rc<RefCell<CopyModeState>>> {
        self.assert_unborrowed();
        let records = self
            .records
            .borrow();
        let ui = records.get(pane)?;
        ui.copy_mode_state(ui.current_mode_id()?)
    }
}

impl Default for PaneUiState {
    fn default() -> Self {
        Self::new()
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

    fn copy_word(&self, pane: PaneKey, separators: &[u8], x: u32, y: u32) -> Option<BString> {
        let state = self.copy_mode_state(pane)?;
        window_copy_get_word(&state.borrow(), separators, x, y)
    }

    fn copy_line(&self, pane: PaneKey, y: u32) -> Option<BString> {
        let state = self.copy_mode_state(pane)?;
        window_copy_get_line(&state.borrow(), y)
    }

    fn copy_hyperlink(&self, pane: PaneKey, x: u32, y: u32) -> Option<BString> {
        let state = self.copy_mode_state(pane)?;
        window_copy_get_hyperlink(&state.borrow(), x, y)
    }

    fn add_pane_mode_defaults(
        &self,
        pane: PaneKey,
        options: OptionView<'_>,
        start_time_seconds: i64,
        tree: &mut FormatTree<'_>,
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
    use soma_format::format_borrow::FormatBorrow;
    use soma_format::format_tree::FormatFlags;
    use soma_format::jobs::cache_identity::FormatTag;
    use soma_kernel::geometry::Size;
    use soma_mux::spawn::flags::SpawnFlags;
    use soma_mux::window::panes::Panes;
    use soma_slots::slot_map::SlotMap;

    use super::*;
    use crate::mode::copy::mode::WINDOW_VIEW_MODE;
    use crate::mode::descriptor::WindowModeDescriptor;
    use crate::mode::id::ModeId;
    use crate::mode::modes::Modes;
    use crate::mode::panes::display_panes_mode_state::WINDOW_PANES_MODE;
    use crate::mode::window_mode_entry::WindowModeEntry;
    use crate::test_fixtures::{PaneFixture, UiFixture};
    use crate::ui_borrow::UiBorrow;

    fn pane_mode_summary(input: FormatBorrow<'_>, key: PaneKey) -> Option<PaneModeSummary> {
        input
            .mux()
            .with_registry(|models| {
                input
                    .presentation()
                    .pane_mode_summary(models, key)
            })
    }

    /// A tree created before a mode change still reads status facts at each builtin query.
    #[test]
    fn status_formats_follow_the_current_hiding_mode_lazily() {
        use soma_kernel::geometry::Point;
        use soma_mux::window::flags::PaneFlags;

        use crate::mode::panes::display_panes_mode_state::WINDOW_PANES_MODE;
        use crate::mode::window_mode_entry::WindowModeEntry;

        // The pane-number overlay is a real mode that hides pane status.
        let fixture = PaneFixture::new(0);
        let ui = fixture
            .ui()
            .borrow();
        let mux = ui.mux();
        let globals = mux.globals();
        let key = fixture.pane();
        let mut formats =
            FormatTree::new_no_jobs(ui.formats(), None, None, FormatTag::None, FormatFlags::empty());
        formats.defaults_by_key(None, None, None, Some(key));
        for (status, y, visible, hidden) in
            [(1, 1, b"1|0|4".as_slice(), b"0|0|5".as_slice()), (2, -1, b"0|1|4", b"0|0|5")]
        {
            globals
                .global_window_options()
                .borrow_mut()
                .set_number(b"pane-border-status", status);
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.set_position(Point {
                    x: 0,
                    y,
                });
                pane.insert_flags(PaneFlags::ZOOMED);
            });
            let query = b"#{pane_at_top}|#{pane_at_bottom}|#{pane_unzoomed_height}";
            assert_eq!(formats.expand(query), visible);
            let entry = mux.with_registry(|registry| {
                WindowModeEntry::new(
                    registry
                        .pane(key)
                        .unwrap(),
                    None,
                    &WINDOW_PANES_MODE,
                    ui.new_mode_instance(),
                )
            });
            ui.with_pane_ui_mut(key, |ui| ui.insert_mode_entry(0, entry))
                .unwrap();
            assert_eq!(formats.expand(query), hidden);
            ui.with_pane_ui_mut(key, |ui| {
                let id = ui.remove_mode_from_stack(0);
                drop(ui.take_mode_entry(id));
            });
            assert_eq!(formats.expand(query), visible);
        }
    }

    fn insert_mode(ui: UiBorrow<'_>, key: PaneKey, descriptor: &'static WindowModeDescriptor) -> ModeId {
        let instance = ui.new_mode_instance();
        let entry = ui
            .mux()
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
        ui.with_pane_ui_mut(key, |ui| ui.insert_mode_entry(0, entry))
            .unwrap()
    }

    #[test]
    fn mode_facts_and_summary_preserve_empty_fixtures_and_current_descriptor() {
        use crate::test_fixtures;
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let borrow = ui.formats();
        let window = fixture.window(Size::default());
        let unregistered = Panes::new(ui.mux())
            .register_pane(window, None, 0, SpawnFlags::empty())
            .key();
        assert_eq!(ui.with_pane_ui(unregistered, |_| ()), None);
        assert_eq!(borrow.pane_mode_facts(unregistered), Some(PaneModeFacts::default()));
        assert_eq!(
            pane_mode_summary(borrow, unregistered),
            Some(PaneModeSummary {
                count: 0,
                kind: PaneModeKind::Other,
                name: None,
            })
        );
        let registered = test_fixtures::pane(ui, Size::default());
        assert_eq!(borrow.pane_mode_facts(registered), Some(PaneModeFacts::default()));
        insert_mode(ui, registered, &WINDOW_PANES_MODE);
        assert_eq!(
            borrow.pane_mode_facts(registered),
            Some(PaneModeFacts {
                active: true,
                hide_status: true
            })
        );
        assert_eq!(
            pane_mode_summary(borrow, registered),
            Some(PaneModeSummary {
                count: 1,
                kind: PaneModeKind::Other,
                name: Some("panes-mode"),
            })
        );
        insert_mode(ui, registered, &WINDOW_VIEW_MODE);
        assert_eq!(
            borrow.pane_mode_facts(registered),
            Some(PaneModeFacts {
                active: true,
                hide_status: false
            })
        );
        assert_eq!(
            pane_mode_summary(borrow, registered),
            Some(PaneModeSummary {
                count: 2,
                kind: PaneModeKind::View,
                name: Some("view-mode"),
            })
        );
        assert!(Modes::new(ui).is_current(registered, &WINDOW_VIEW_MODE));
        assert!(!Modes::new(ui).is_current(registered, &WINDOW_PANES_MODE));
        assert_eq!(Modes::new(ui).with_current(unregistered, |_| ()), None);
    }

    #[test]
    fn format_search_port_keeps_raw_bytes_and_regex_without_copying() {
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let key = SlotMap::<PaneKey, ()>::new().insert(());
        ui.panes()
            .register(key);
        let text = BString::from(b"a\xff".as_slice());
        let address = text.as_ptr();
        ui.with_pane_ui_mut(key, |ui| ui.set_search(Some(text), true));
        let access = ui
            .formats()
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
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let mut keys = SlotMap::<PaneKey, ()>::new();
        let old = keys.insert(());
        keys.remove(old);
        let next = keys.insert(());
        ui.panes()
            .register(old);
        drop(
            ui.panes()
                .take(old),
        );
        ui.panes()
            .register(next);
        ui.with_pane_ui_mut(next, |ui| ui.set_search(Some(b"new-generation".into()), true));
        let borrow = ui.formats();
        assert_eq!(borrow.pane_mode_facts(old), None);
        assert_eq!(
            ui.mux()
                .with_registry(|models| borrow
                    .presentation()
                    .pane_mode_summary(models, old)),
            None
        );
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

    /// Given panes in no mode (two titled panes with screens, one without screens, one absent key), when the format
    /// fixture's modeless presentation and this presentation are queried alike, then every answer is the same.
    #[test]
    fn modeless_fixture_presentation_matches_the_ui_presentation_without_modes() {
        use soma_config::options::option_owner::OptionOwner;
        use soma_format::pane_presentation_access::PaneModeValue;

        use crate::test_fixtures;

        // Given
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let mux = ui.mux();
        // Titles live on an initialized grid, so the titled panes have a size.
        let size = Size {
            width: 10,
            height: 3,
        };
        let titled = test_fixtures::pane(ui, size);
        let other = test_fixtures::pane(ui, size);
        for (key, title) in [(titled, b"zeta".as_slice()), (other, b"alpha")] {
            // The server initializes a base screen when it finishes a pane; the model step leaves it bare.
            let resources = ui.screen_resources();
            mux.with_registry_and_screens_mut(|_, screens| {
                let base = screens
                    .get_mut(key)
                    .unwrap()
                    .base_mut();
                base.init(resources, size.width, size.height, 0);
                base.set_title(title, false)
            });
        }
        let window = fixture.window(size);
        let screenless = Panes::new(mux)
            .register_pane(window, None, 0, SpawnFlags::empty())
            .key();
        drop(
            mux.screens()
                .borrow_mut()
                .take(screenless),
        );
        let absent = test_fixtures::pane(ui, size);
        let panes = Panes::new(mux);
        panes.detach_destroyed_pane(absent);
        panes.finish_pane_destroy(absent);
        drop(
            panes
                .take_reclaimable_pane(absent)
                .unwrap(),
        );
        drop(
            ui.panes()
                .take(absent),
        );
        let keys = [titled, other, screenless, absent];
        let production = ui
            .formats()
            .presentation();
        let modeless = ModelessPresentation;
        let answers = |access: &dyn PanePresentationAccess| {
            let mut answers = Vec::new();
            for key in keys {
                let (facts, summary) = mux.with_registry(|models| {
                    (access.pane_mode_facts(models, key), access.pane_mode_summary(models, key))
                });
                answers.push(format!("{key:?} facts={facts:?} summary={summary:?}"));
                let mut visible = Vec::new();
                // A default screen has no grid, so only the title is read from the visible screen.
                access.visit_visible_pane_screen(mux.mux(), mux.screens(), key, &mut |screen| {
                    visible.push(BString::from(screen.title()))
                });
                answers.push(format!("{key:?} visible={visible:?}"));
                let mut search = Vec::new();
                access.with_pane_search(key, &mut |text, regex| search.push((text.map(BString::from), regex)));
                answers.push(format!("{key:?} search={search:?}"));
                let options = fixture.options(OptionOwner::Global);
                for value in [
                    PaneModeValue::CursorHyperlink,
                    PaneModeValue::CursorWord,
                    PaneModeValue::CursorLine,
                    PaneModeValue::SearchMatch,
                ] {
                    answers.push(format!("{key:?} value={:?}", access.pane_mode_value(key, value, options)));
                }
                answers.push(format!(
                    "{key:?} copy={:?}|{:?}|{:?}",
                    access.copy_word(key, b" ", 0, 0),
                    access.copy_line(key, 0),
                    access.copy_hyperlink(key, 0, 0)
                ));
                let mut tree = FormatTree::new(ui.formats(), None, None, FormatTag::None, FormatFlags::empty());
                access.add_pane_mode_defaults(key, options, 0, &mut tree);
                let mut entries = Vec::new();
                tree.each(|name, value| entries.push((BString::from(name), value.map(BString::from))));
                answers.push(format!("{key:?} defaults={entries:?}"));
                let screens = mux
                    .screens()
                    .borrow();
                for right in keys {
                    answers.push(format!(
                        "{key:?}<>{right:?} titles={:?}",
                        access.compare_pane_titles(&screens, key, right)
                    ));
                }
            }
            answers
        };

        // When
        let expected = answers(production);
        let actual = answers(&modeless);

        // Then
        assert_eq!(actual, expected);
    }

    /// A modeless role answers only from mux identity and base screens, never UI state.
    struct ModelessPresentation;

    impl ModelessPresentation {
        fn with_base<R>(screens: Option<&PaneScreens>, read: impl FnOnce(&Screen) -> R) -> R {
            match screens {
                Some(screens) => read(screens.base()),
                None => read(&Screen::default()),
            }
        }
    }

    impl PanePresentationAccess for ModelessPresentation {
        fn pane_mode_facts(&self, models: &ModelRegistry, key: PaneKey) -> Option<PaneModeFacts> {
            models.pane(key)?;
            Some(PaneModeFacts::default())
        }
        fn visit_visible_pane_screen(
            &self,
            mux: &MuxState,
            screens: &PaneScreenStore,
            key: PaneKey,
            read: &mut dyn FnMut(&Screen),
        ) {
            let models = mux.borrow_registry();
            if models
                .pane(key)
                .is_some()
            {
                Self::with_base(
                    screens
                        .borrow()
                        .get(key),
                    read,
                );
            }
        }
        fn with_pane_search(&self, _: PaneKey, read: &mut dyn FnMut(Option<&BStr>, bool)) {
            read(None, false);
        }
        fn pane_mode_summary(&self, models: &ModelRegistry, key: PaneKey) -> Option<PaneModeSummary> {
            models.pane(key)?;
            Some(PaneModeSummary {
                count: 0,
                kind: PaneModeKind::Other,
                name: None,
            })
        }
        fn pane_mode_value(&self, _: PaneKey, _: PaneModeValue, _: OptionView<'_>) -> Option<BString> {
            None
        }
        fn copy_word(&self, _: PaneKey, _: &[u8], _: u32, _: u32) -> Option<BString> {
            None
        }
        fn copy_line(&self, _: PaneKey, _: u32) -> Option<BString> {
            None
        }
        fn copy_hyperlink(&self, _: PaneKey, _: u32, _: u32) -> Option<BString> {
            None
        }
        fn add_pane_mode_defaults(&self, _: PaneKey, _: OptionView<'_>, _: i64, _: &mut FormatTree<'_>) {}
        fn compare_pane_titles(
            &self,
            screens: &CompanionSlots<PaneKey, PaneScreens>,
            left: PaneKey,
            right: PaneKey,
        ) -> Ordering {
            Self::with_base(screens.get(left), |left| {
                Self::with_base(screens.get(right), |right| {
                    left.title()
                        .cmp(right.title())
                })
            })
        }
    }
}

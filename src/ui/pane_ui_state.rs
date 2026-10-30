use std::cell::RefCell;
use std::cmp::Ordering;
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
    pub(crate) fn copy_mode_state(&self, pane: PaneKey) -> Option<Rc<RefCell<CopyModeState>>> {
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
    use crate::format::test_support::{format_borrow, format_tree};
    use crate::format::{FormatFlags, FormatTag};
    use crate::kernel::geometry::Size;
    use crate::mux::test_support::{model_registry, pane};
    use crate::ui::UiBorrow;
    use crate::ui::mode::copy::WINDOW_VIEW_MODE;
    use crate::ui::mode::descriptor::WindowModeDescriptor;
    use crate::ui::mode::descriptor::probe::{ModeFixture, ModeFormatContext};
    use crate::ui::mode::id::ModeId;
    use crate::ui::mode::panes::WindowPanesFlags;
    use crate::ui::mode::{ModeCtx, Modes, WindowModeEntry};
    use crate::ui::test_support::{PaneFixture, UiFixture};

    /// A tree created before a mode change still reads status facts at each builtin query.
    #[test]
    fn status_formats_follow_the_current_hiding_mode_lazily() {
        use crate::kernel::geometry::Point;
        use crate::mux::window::PaneFlags;
        use crate::ui::mode::WindowModeEntry;
        use crate::ui::mode::descriptor::probe::ModeFixture;
        use crate::ui::mode::panes::WindowPanesFlags;

        static MODE: ModeFixture =
            ModeFixture::new(&MODE, "hidden-status", WindowPanesFlags::HIDE_PANE_STATUS, |_, ()| {});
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
                    MODE.descriptor(),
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

    mod refresh {
        use super::*;
        use crate::config::options::OptionDef;
        use crate::emulator::pane_screens::ScreenFlags;
        use crate::format::pane_styles::PaneStyles;
        use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
        use crate::kernel::colour::{AnsiColour, Colour};
        use crate::mux::test_support::window;
        use crate::mux::window::Pane;

        /// An inactive pane whose window options may read its default colour recursively.
        fn pane(style: &[u8]) -> (UiFixture, PaneKey) {
            let fixture = UiFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let globals = mux.globals();
            for name in [
                b"pane-scrollbars".as_slice(),
                b"pane-scrollbars-position",
                b"window-style",
                b"window-active-style",
            ] {
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_default(OptionDef::find(name).unwrap(), None);
            }
            globals
                .global_window_options()
                .borrow_mut()
                .set_string(b"window-style", style, false);
            let key = crate::ui::test_support::pane(fixture.borrow(), Size::default());
            mux.with_registry_and_screens_mut(|registry, screens| {
                // An inactive pane, so `window-style` (not `window-active-style`) applies.
                let window = registry
                    .pane(key)
                    .unwrap()
                    .window_key()
                    .unwrap();
                window::set_active_key(
                    registry
                        .window_mut(window)
                        .unwrap(),
                    None,
                );
                let palette = screens
                    .get_mut(key)
                    .unwrap()
                    .colour_palette_mut();
                palette.set_foreground(Colour::Basic(AnsiColour::Red));
                palette.set_background(Colour::Basic(AnsiColour::Blue));
                screens
                    .get_mut(key)
                    .unwrap()
                    .insert_flags(ScreenFlags::STYLECHANGED);
            });
            (fixture, key)
        }

        /// Adapts the current default-colour entry point to an owned result for assertions.
        fn colours(ui: UiBorrow<'_>, key: PaneKey) -> (Cell, u32) {
            PaneStyles::new(ui.formats(), key).colours()
        }

        mod refresh_order {
            use super::*;
            use crate::format::FormatTree;
            use crate::ui::mode::WindowModeEntry;
            use crate::ui::mode::descriptor::probe::{ModeFixture, ModeFormatContext};
            use crate::ui::mode::panes::WindowPanesFlags;
            use bstr::BString;

            fn active_observation(tree: &mut FormatTree<'_>) -> Option<BString> {
                let key = tree
                    .with_pane(Pane::model_key)
                    .unwrap();
                let input = tree.borrow();
                assert!(
                    !input
                        .pane_screens()
                        .flags(key)
                        .contains(ScreenFlags::STYLECHANGED)
                );
                let [(normal, normal_dim), (active, active_dim)] = input
                    .pane_screens()
                    .window_styles(key);
                assert_eq!(
                    (normal.foreground, normal.background, normal_dim),
                    (Colour::Basic(AnsiColour::White), Colour::Basic(AnsiColour::Black), 17)
                );
                assert_eq!(
                    (active.foreground, active.background, active_dim),
                    (Colour::Basic(AnsiColour::Red), Colour::Basic(AnsiColour::Blue), 23)
                );
                let recursive = PaneStyles::new(input, key)
                    .colours()
                    .0;
                assert_eq!((recursive.foreground, recursive.background), (active.foreground, active.background));
                assert_eq!(
                    input
                        .pane_screens()
                        .window_styles(key)[1]
                        .1,
                    23,
                    "recursive read retains old active dim"
                );
                // The normal base must sample the palette again after active expansion has returned.
                input
                    .pane_screens()
                    .with_pane_mut(key, |screens| {
                        let palette = screens.colour_palette_mut();
                        palette.set_foreground(Colour::Basic(AnsiColour::Yellow));
                        palette.set_background(Colour::Basic(AnsiColour::Cyan));
                    })
                    .unwrap();
                Some(
                    b"fg=green,dim=37"
                        .as_slice()
                        .into(),
                )
            }

            fn normal_observation(tree: &mut FormatTree<'_>) -> Option<BString> {
                assert_eq!(
                    format_tree::get(tree, b"active_observation"),
                    Some(
                        b"fg=green,dim=37"
                            .as_slice()
                            .into()
                    ),
                    "both styles use the same reader/tree"
                );
                let key = tree
                    .with_pane(Pane::model_key)
                    .unwrap();
                let input = tree.borrow();
                let [(normal, normal_dim), (active, active_dim)] = input
                    .pane_screens()
                    .window_styles(key);
                assert_eq!(
                    (active.foreground, active.background, active_dim),
                    (Colour::Basic(AnsiColour::Green), Colour::Basic(AnsiColour::Blue), 37)
                );
                assert_eq!(
                    (normal.foreground, normal.background, normal_dim),
                    (Colour::Basic(AnsiColour::Yellow), Colour::Basic(AnsiColour::Cyan), 17)
                );
                let window = tree
                    .with_pane(|pane| {
                        pane.window_key()
                            .unwrap()
                    })
                    .unwrap();
                {
                    let mux = input.mux();
                    let mut models = mux
                        .mux()
                        .registry()
                        .borrow_mut();
                    window::set_active_key(
                        models
                            .window_mut(window)
                            .unwrap(),
                        None,
                    );
                }
                let recursive = PaneStyles::new(input, key)
                    .colours()
                    .0;
                assert_eq!((recursive.foreground, recursive.background), (normal.foreground, normal.background));
                assert_eq!(
                    input
                        .pane_screens()
                        .window_styles(key)[0]
                        .1,
                    17,
                    "recursive read retains old normal dim"
                );
                Some(
                    b"fg=magenta,dim=12"
                        .as_slice()
                        .into(),
                )
            }

            fn formats(_: &ModeFormatContext<'_>, tree: &mut FormatTree<'_>) {
                tree.add_callback(b"active_observation", active_observation);
                tree.add_callback(b"normal_observation", normal_observation);
            }

            static MODE: ModeFixture = {
                let mut mode = ModeFixture::new(&MODE, "style-observer", WindowPanesFlags::empty(), |_, ()| {});
                mode.set_formats(Some(formats));
                mode
            };

            /// C tty.c:2986–3023: publish active/normal bases before expansion, keep old dim on recursion, then resample active.
            #[test]
            fn recursive_callbacks_observe_each_cache_stage_and_final_active_selection() {
                let (core, key) = pane(b"#{normal_observation}");
                let mux = core
                    .borrow()
                    .mux();
                let globals = mux.globals();
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_string(b"window-active-style", b"#{active_observation}", false);
                let instance = core
                    .borrow()
                    .new_mode_instance();
                let entry = mux.with_registry_mut(|registry| {
                    let window = registry
                        .pane(key)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    window::set_active_key(
                        registry
                            .window_mut(window)
                            .unwrap(),
                        Some(key),
                    );
                    WindowModeEntry::new(
                        registry
                            .pane(key)
                            .unwrap(),
                        None,
                        MODE.descriptor(),
                        instance,
                    )
                });
                core.borrow()
                    .with_pane_ui_mut(key, |ui| ui.insert_mode_entry(0, entry))
                    .unwrap();
                mux.screens()
                    .set_window_style(
                        key,
                        false,
                        Cell {
                            foreground: Colour::Basic(AnsiColour::White),
                            background: Colour::Basic(AnsiColour::Black),
                            ..GRID_DEFAULT_CELL
                        },
                        17,
                    );
                mux.screens()
                    .set_window_style(
                        key,
                        true,
                        Cell {
                            foreground: Colour::Basic(AnsiColour::Yellow),
                            background: Colour::Basic(AnsiColour::White),
                            ..GRID_DEFAULT_CELL
                        },
                        23,
                    );

                let (cell, dim) = colours(core.borrow(), key);

                assert_eq!(
                    (cell.foreground, cell.background, dim),
                    (Colour::Basic(AnsiColour::Magenta), Colour::Basic(AnsiColour::Cyan), 12)
                );
                let [(_, normal_dim), (_, active_dim)] = mux
                    .screens()
                    .window_styles(key);
                assert_eq!((normal_dim, active_dim), (12, 37));
                // A clean cache hit must not construct another reader or invoke the stage observers again.
                assert_eq!(colours(core.borrow(), key), (cell, dim));
            }
        }
    }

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
        let mut mode = ModeFixture::new(&MODE, "port-mode", WindowPanesFlags::HIDE_PANE_STATUS, free);
        mode.set_formats(Some(formats));
        mode
    };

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
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let borrow = ui.formats();
        let unregistered = ui
            .mux()
            .with_registry_mut(|registry| model_registry::insert_pane(registry, pane::empty()));
        assert_eq!(ui.with_pane_ui(unregistered, |_| ()), None);
        assert_eq!(borrow.pane_mode_facts(unregistered), Some(PaneModeFacts::default()));
        assert_eq!(
            format_borrow::pane_mode_summary(borrow, unregistered),
            Some(PaneModeSummary {
                count: 0,
                kind: PaneModeKind::Other,
                name: None,
            })
        );
        let registered = crate::ui::test_support::pane(ui, Size::default());
        assert_eq!(borrow.pane_mode_facts(registered), Some(PaneModeFacts::default()));
        insert_mode(ui, registered, MODE.descriptor());
        assert_eq!(
            borrow.pane_mode_facts(registered),
            Some(PaneModeFacts {
                active: true,
                hide_status: true
            })
        );
        assert_eq!(
            format_borrow::pane_mode_summary(borrow, registered),
            Some(PaneModeSummary {
                count: 1,
                kind: PaneModeKind::Other,
                name: Some("port-mode"),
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
            format_borrow::pane_mode_summary(borrow, registered),
            Some(PaneModeSummary {
                count: 2,
                kind: PaneModeKind::View,
                name: Some("view-mode"),
            })
        );
        assert!(Modes::new(ui).is_current(registered, &WINDOW_VIEW_MODE));
        assert!(!Modes::new(ui).is_current(registered, MODE.descriptor()));
        assert_eq!(Modes::new(ui).with_current(unregistered, |_| ()), None);
    }

    #[test]
    fn format_search_port_keeps_raw_bytes_and_regex_without_copying() {
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let key = PaneKey::from_parts(1, 1).unwrap();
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
        let borrow = ui.formats();
        assert_eq!(borrow.pane_mode_facts(old), None);
        assert_eq!(format_borrow::pane_mode_summary(borrow, old), None);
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
        use crate::config::options::OptionOwner;
        use crate::format::pane_presentation_access::PaneModeValue;
        use crate::format::test_support::ModelessPresentation;

        // Given
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let mux = ui.mux();
        // Titles live on an initialized grid, so the titled panes have a size.
        let size = Size {
            width: 10,
            height: 3,
        };
        let titled = crate::ui::test_support::pane(ui, size);
        let other = crate::ui::test_support::pane(ui, size);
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
        let screenless = mux.with_registry_mut(|registry| model_registry::insert_pane(registry, pane::empty()));
        let absent = PaneKey::from_parts(97, 3).unwrap();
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
                let options = fixture
                    .mux_fixture()
                    .options(OptionOwner::Global);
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
}

use crate::deadline::ModeInstance;
use crate::kernel::model_key::PaneKey;
use crate::mux::window::Pane;
use crate::ui::mode::ModeKind;
use crate::ui::mode::descriptor::WindowModeDescriptor;
use crate::ui::mode::id::ModeId;
use crate::ui::mode::state::ModeState;

/// PaneUi-owned mode instance, mirroring `struct window_mode_entry` with deferred storage reclamation.
/// Its kind is current before initialization finishes, but only initialized state
/// supplies a visible screen. Logical removal does not reclaim storage during active dispatch.
pub struct WindowModeEntry {
    id: ModeId,
    source_pane: Option<PaneKey>,
    kind: ModeKind,
    state: Option<ModeState>,
    initialized: bool,
    removed: bool,
    dispatch_depth: usize,
    prefix: u32,
    kill: i32,
}

impl WindowModeEntry {
    /// Creates an uninitialized entry with numeric prefix one and no kill-on-exit request.
    /// The caller inserts it into the pane before invoking its initializer; pane references become keys.
    pub(crate) fn new(
        pane: &Pane,
        source_pane: Option<&Pane>,
        descriptor: &'static WindowModeDescriptor,
        instance: ModeInstance,
    ) -> Box<Self> {
        Box::new(Self {
            id: ModeId::new(pane.model_key(), instance),
            source_pane: source_pane.map(Pane::model_key),
            kind: descriptor.kind(),
            state: None,
            initialized: false,
            removed: false,
            dispatch_depth: 0,
            prefix: 1,
            kill: 0,
        })
    }

    /// Exact pane and instance identity, unchanged by stack moves or logical removal.
    #[inline]
    pub(crate) fn id(&self) -> ModeId {
        self.id
    }

    /// Non-owning source pane key saved by initialization, if a separate source was supplied.
    pub(super) fn source_pane(&self) -> Option<PaneKey> {
        self.source_pane
    }

    /// Mode identity available before state initialization finishes, independent of behaviour dispatch.
    pub fn kind(&self) -> ModeKind {
        self.kind
    }

    /// Presentation metadata keyed by the stored kind, with no production callbacks.
    pub(crate) fn descriptor(&self) -> &'static WindowModeDescriptor {
        self.kind
            .metadata()
    }

    /// Borrows state already installed by the initializer; accessing it before installation panics.
    pub(crate) fn state(&self) -> &ModeState {
        self.state
            .as_ref()
            .expect("mode state is absent")
    }

    /// An initializing entry already identifies the current mode, but cannot supply its visible screen yet.
    pub(crate) fn visible_state(&self) -> Option<&ModeState> {
        self.initialized
            .then(|| self.state())
    }

    /// Owns initializer state before formats may query it; screen publication happens separately.
    pub(crate) fn install_state(&mut self, state: ModeState) {
        self.state = Some(state);
    }

    /// Publishes the installed state's screen after successful initialization.
    pub(crate) fn finish_initialization(&mut self) {
        self.initialized = true;
    }

    /// Numeric repetition prefix consumed by mode commands, initially one.
    pub(crate) fn prefix(&self) -> u32 {
        self.prefix
    }

    /// Records the next command's repetition prefix without changing instance identity.
    pub(super) fn set_prefix(&mut self, prefix: u32) {
        self.prefix = prefix;
    }

    /// Pins entry storage for one nested callback until the matching `leave_dispatch`.
    pub(super) fn enter_dispatch(&mut self) {
        self.dispatch_depth += 1;
    }

    /// Removed entries remain owned until the outermost callback has returned.
    /// Requires a matching dispatch entry; `true` authorizes the caller to reclaim this removed entry.
    pub(super) fn leave_dispatch(&mut self) -> bool {
        self.dispatch_depth -= 1;
        self.removed && !self.is_dispatching()
    }

    /// Whether an active callback still owns this entry's storage.
    pub(super) fn is_dispatching(&self) -> bool {
        self.dispatch_depth != 0
    }

    /// Marks logical removal without reclaiming an entry an active callback still owns.
    pub(super) fn mark_removed(&mut self) {
        self.removed = true;
    }

    /// Whether exiting this mode also requests destruction of its pane.
    pub(super) fn kill_on_exit(&self) -> bool {
        self.kill != 0
    }

    /// Records the exit kill request; zero keeps the pane and any nonzero count requests its destruction.
    pub(crate) fn set_kill_count(&mut self, kill: i32) {
        self.kill = kill;
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    use super::{ModeInstance, ModeState, Pane, WindowModeDescriptor, WindowModeEntry};

    /// Creates an uninitialized mode entry with its pane and instance identity.
    pub fn new(
        pane: &Pane,
        source_pane: Option<&Pane>,
        descriptor: &'static WindowModeDescriptor,
        instance: ModeInstance,
    ) -> Box<WindowModeEntry> {
        WindowModeEntry::new(pane, source_pane, descriptor, instance)
    }

    /// Installs the mode initializer's state.
    pub fn install_state(entry: &mut WindowModeEntry, state: ModeState) {
        entry.install_state(state);
    }

    /// Publishes the initialized mode's screen.
    pub fn finish_initialization(entry: &mut WindowModeEntry) {
        entry.finish_initialization();
    }

    /// The initialized state available for visible-screen selection.
    pub fn visible_state(entry: &WindowModeEntry) -> Option<&ModeState> {
        entry.visible_state()
    }

    /// The mode entry's numeric command repetition prefix.
    pub fn prefix(entry: &WindowModeEntry) -> u32 {
        entry.prefix()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::screen::{CursorStyle, Screen, ScreenMode};
    use crate::emulator::test_support::screen::set_cursor_style;
    use crate::format::FormatTree;
    use crate::kernel::geometry::Size;
    use crate::kernel::mux_id::WindowId;
    use crate::mux::test_support;
    use crate::mux::test_support::{model_registry, pane, pane_records_mut, window};
    use crate::mux::window::{WINDOW_PANE_COPY_MODE, WINDOW_PANE_NO_MODE, WINDOW_PANE_VIEW_MODE};
    use crate::ui::UiBorrow;
    use crate::ui::mode::copy::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};
    use crate::ui::mode::descriptor::ModeInitArgs;
    use crate::ui::mode::descriptor::probe::{ModeFixture, ModeFormatContext};
    use crate::ui::mode::panes::WindowPanesFlags;
    use crate::ui::mode::state::ModeStateScreen;
    use crate::ui::mode::test_support::{TEST_MODE_DESCRIPTOR, TestMode, install_mode_screen, test_mode_free};
    use crate::ui::mode::{ModeCtx, Modes};

    /// A registered pane in a window, as required by format defaults.
    fn mode_pane(ui: UiBorrow<'_>) -> PaneKey {
        let pane = crate::ui::test_support::pane(ui, Size::default());
        ui.mux()
            .with_registry_and_screens_mut(|_, screens| {
                let pane = screens
                    .get_mut(pane)
                    .unwrap();
                set_cursor_style(pane.base_mut(), CursorStyle::Block);
            });
        pane
    }
    use crate::ui::test_support::UiFixture;
    use bstr::BString;
    use std::ptr;

    mod classification {
        use super::*;

        /// Given mode descriptors in stack order, when queried, then only the current copy or view mode counts.
        #[test]
        fn current_descriptor_selects_copy_view_or_no_mode() {
            // Given
            let fixture = UiFixture::new();
            let key = mode_pane(fixture.borrow());
            fixture
                .borrow()
                .with_pane_ui_mut(key, |pane| {
                    assert_eq!(pane.mode(), WINDOW_PANE_NO_MODE);
                    for (descriptor, expected) in [
                        (&WINDOW_COPY_MODE, WINDOW_PANE_COPY_MODE),
                        (&WINDOW_VIEW_MODE, WINDOW_PANE_VIEW_MODE),
                        (TEST_MODE_DESCRIPTOR.descriptor(), WINDOW_PANE_NO_MODE),
                    ] {
                        // When
                        let entry = fixture
                            .borrow()
                            .mux()
                            .with_registry(|registry| {
                                WindowModeEntry::new(
                                    registry
                                        .pane(key)
                                        .unwrap(),
                                    None,
                                    descriptor,
                                    fixture
                                        .borrow()
                                        .new_mode_instance(),
                                )
                            });
                        pane.insert_mode_entry(0, entry);
                        // Then
                        assert_eq!(pane.mode(), expected, "{:?}", descriptor.name());
                    }
                });
        }
    }

    mod initialization {
        use super::*;

        /// Given an initializing mode above a visible mode, when state is installed and then initialized,
        /// then its descriptor is current immediately but its screen is visible only after initialization.
        #[test]
        fn current_descriptor_precedes_visible_screen_until_initialization_finishes() {
            // Given
            let fixture = UiFixture::new();
            let key = mode_pane(fixture.borrow());
            let mut screen = Screen::default();
            set_cursor_style(&mut screen, CursorStyle::Bar);
            let previous = install_mode_screen(fixture.borrow(), key, screen);
            let instance = fixture
                .borrow()
                .new_mode_instance();
            let entry = fixture
                .borrow()
                .mux()
                .with_registry(|registry| {
                    WindowModeEntry::new(
                        registry
                            .pane(key)
                            .unwrap(),
                        None,
                        &WINDOW_VIEW_MODE,
                        instance,
                    )
                });
            fixture
                .borrow()
                .with_pane_ui_mut(key, |pane| {
                    let current = pane.insert_mode_entry(0, entry);
                    assert!(ptr::eq(
                        pane.current_mode_descriptor()
                            .unwrap(),
                        &WINDOW_VIEW_MODE
                    ));
                    assert_eq!(
                        pane.visible_mode()
                            .unwrap()
                            .with_screen(|screen| screen.cursor_style()),
                        CursorStyle::Bar
                    );

                    // When
                    let mut screen = Screen::default();
                    set_cursor_style(&mut screen, CursorStyle::Underline);
                    let (state, _) = ModeState::new(TestMode::new(Some(Box::new(screen))), false);
                    pane.mode_entry_mut(current)
                        .unwrap()
                        .install_state(state);

                    // Then
                    assert_eq!(
                        pane.visible_mode()
                            .unwrap()
                            .with_screen(|screen| screen.cursor_style()),
                        CursorStyle::Bar
                    );

                    // When / Then
                    pane.mode_entry_mut(current)
                        .unwrap()
                        .finish_initialization();
                    assert_eq!(
                        pane.visible_mode()
                            .unwrap()
                            .with_screen(|screen| screen.cursor_style()),
                        CursorStyle::Underline
                    );
                    assert_eq!(pane.remove_mode_from_stack(0), current);
                    drop(pane.take_mode_entry(current));
                    assert_eq!(pane.current_mode_id(), Some(previous));
                    assert_eq!(
                        pane.visible_mode()
                            .unwrap()
                            .with_screen(|screen| screen.cursor_style()),
                        CursorStyle::Bar
                    );
                });
        }
    }

    mod command_prefix {
        use super::*;
        use crate::ui::mode::ModeCtx;

        /// Given a newly installed mode, when its command prefix changes, then identity and screen stay intact.
        #[test]
        fn changing_prefix_preserves_mode_identity_and_visible_screen() {
            // Given
            let fixture = UiFixture::new();
            let ui = fixture.borrow();
            let pane = mode_pane(fixture.borrow());
            let mut screen = Screen::default();
            set_cursor_style(&mut screen, CursorStyle::Bar);
            let mode = install_mode_screen(ui, pane, screen);
            ui.with_mode(|input| {
                let context = ModeCtx::new(ui, input, mode);
                assert_eq!(context.prefix(), 1);
                assert_eq!(context.source_pane_key(), None);

                // When
                context.set_prefix(7);

                // Then
                assert_eq!(context.prefix(), 7);
                assert_eq!(context.id(), mode);
                ui.with_pane_ui(pane, |pane| {
                    assert_eq!(pane.current_mode_id(), Some(mode));
                    assert_eq!(
                        pane.visible_mode()
                            .unwrap()
                            .with_screen(|screen| screen.cursor_style()),
                        CursorStyle::Bar
                    );
                });
            });
        }
    }

    /// Given a mode screen, when its stack entry is popped, then formats return to the base screen.
    #[test]
    fn visible_screen_formats_follow_the_mode_stack() {
        // Given
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let pane = mode_pane(fixture.borrow());
        let mut screen = Screen::default();
        set_cursor_style(&mut screen, CursorStyle::Bar);
        screen.set_mode(ScreenMode::BRACKET_PASTE);
        let mode = install_mode_screen(ui, pane, screen);

        // When / Then
        let mut tree =
            crate::format::FormatTree::new_with_defaults(ui.formats(), None, None, None, None, Some(pane));
        assert_eq!(tree.expand(b"#{cursor_shape},#{bracket_paste_flag}"), BString::from("bar,1"));
        ui.with_pane_ui_mut(pane, |pane| {
            assert_eq!(pane.remove_mode_from_stack(0), mode);
            drop(pane.take_mode_entry(mode));
        });
        let mut tree =
            crate::format::FormatTree::new_with_defaults(ui.formats(), None, None, None, None, Some(pane));
        assert_eq!(tree.expand(b"#{cursor_shape},#{bracket_paste_flag}"), BString::from("block,0"));
    }

    /// Given a shared mode-state borrow, reading the visible screen takes another shared borrow.
    #[test]
    fn visible_screen_reads_beside_a_shared_mode_borrow() {
        // Given
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let pane = mode_pane(fixture.borrow());
        let mut screen = Screen::default();
        set_cursor_style(&mut screen, CursorStyle::Bar);
        let mode = install_mode_screen(ui, pane, screen);
        let state = Modes::new(ui)
            .with_mode(mode, |context| context.state::<TestMode>())
            .unwrap();
        let state = state.borrow();

        // When / Then
        let style = ui
            .with_pane_ui(pane, |ui| {
                ui.visible_mode()
                    .unwrap()
                    .with_screen(|screen| screen.cursor_style())
            })
            .unwrap();
        assert_eq!(style, CursorStyle::Bar);
        assert_eq!(
            state
                .screen()
                .as_deref()
                .unwrap()
                .cursor_style(),
            style,
            "the shared mode borrow remains live beside the read"
        );
    }

    struct FormatQueryingMode {
        screen: Option<Box<Screen>>,
        formats_seen: bool,
    }

    impl ModeStateScreen for FormatQueryingMode {
        fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
            read(
                self.screen
                    .as_deref()
                    .expect("mode screen is with its writer"),
            )
        }

        fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
            access(&mut self.screen)
        }
    }

    fn format_querying_mode_init(context: &mut ModeCtx<'_>, _arguments: ModeInitArgs<'_>) -> bool {
        let pane = context
            .id()
            .pane();
        drop(context.install_state(
            FormatQueryingMode {
                screen: Some(Box::default()),
                formats_seen: false,
            },
            false,
        ));

        let _tree = crate::format::FormatTree::new_with_defaults(
            context
                .input()
                .formats(),
            None,
            None,
            None,
            None,
            Some(pane),
        );
        true
    }

    fn format_querying_mode_formats(context: &ModeFormatContext<'_>, _tree: &mut FormatTree) {
        let state = context.state::<FormatQueryingMode>();
        state
            .borrow_mut()
            .formats_seen = true;
    }

    static FORMAT_QUERYING_MODE_DESCRIPTOR: ModeFixture = {
        let mut mode = ModeFixture::new(
            &FORMAT_QUERYING_MODE_DESCRIPTOR,
            "format-querying-test-mode",
            WindowPanesFlags::empty(),
            test_mode_free,
        );
        mode.set_formats(Some(format_querying_mode_formats));
        mode
    };

    /// Marks a hand-inserted mode as initialized, as `Modes::set_pane` does after init.
    fn mark_mode_initialized(ui: UiBorrow<'_>, id: ModeId) {
        ui.with_pane_ui_mut(id.pane(), |pane| {
            let entry = pane
                .mode_entry_mut(id)
                .expect("test mode entry disappeared");
            entry.finish_initialization();
        })
        .unwrap();
    }

    #[test]
    fn mode_init_installs_state_before_reentrant_format_query() {
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let mux = ui.mux();
        let window_owner = test_support::window(mux, Size::default());
        let window_key = mux.with_registry_mut(|registry| {
            let key = model_registry::insert_window(registry, window_owner);
            window::bind(
                registry
                    .window_mut(key)
                    .unwrap(),
                WindowId::new(79),
                key,
            );
            key
        });
        let settings = crate::mux::emulator_settings::default_emulator_settings().window_defaults;
        let (pane_owner, screens, _, _) = pane::new(mux, window_key, 80, 24, settings);
        let pane_key = mux.with_registry_and_screens_mut(|registry, records| {
            let key = pane_records_mut::create_pane(registry, pane_owner);
            records
                .register(key, screens)
                .unwrap();
            let window = registry
                .window_mut(window_key)
                .unwrap();
            window.insert_pane_at(0, 0, key);
            window::set_active_key(window, Some(key));
            key
        });
        let instance = ui.new_mode_instance();
        let pane_uis = ui.panes();
        pane_uis.register(pane_key);
        let entry = mux.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .unwrap();
            WindowModeEntry::new(pane, None, FORMAT_QUERYING_MODE_DESCRIPTOR.descriptor(), instance)
        });
        let id = ui
            .with_pane_ui_mut(pane_key, |ui| ui.insert_mode_entry(0, entry))
            .unwrap();
        let initialized = Modes::new(ui)
            .with_mode(id, |context| {
                format_querying_mode_init(
                    context,
                    ModeInitArgs {
                        item: None,
                        target: None,
                        arguments: None,
                    },
                )
            })
            .expect("initializing mode disappeared");
        assert!(initialized);
        let formats_seen = Modes::new(ui)
            .with_mode(id, |context| {
                let state = context.state::<FormatQueryingMode>();
                state
                    .borrow()
                    .formats_seen
            })
            .expect("initialized mode disappeared");
        assert!(formats_seen);

        ui.with_pane_ui_mut(pane_key, |pane| {
            assert_eq!(pane.remove_mode_from_stack(0), id);
            drop(pane.take_mode_entry(id));
        });
    }

    /// Given a mode stack, only initialized entries replace the base screen in stack order.
    #[test]
    fn pane_screen_uses_only_initialized_modes_in_stack_order() {
        // Given
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let mux = ui.mux();
        let pane_key = crate::ui::test_support::pane(ui, Size::default());
        let insert_mode = || {
            let instance = ui.new_mode_instance();
            let entry = mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .unwrap();
                WindowModeEntry::new(pane, None, TEST_MODE_DESCRIPTOR.descriptor(), instance)
            });
            ui.with_pane_ui_mut(pane_key, |ui| ui.insert_mode_entry(0, entry))
                .unwrap()
        };
        mux.with_registry_and_screens(|_, screens| {
            let pane = screens
                .get(pane_key)
                .unwrap();
            assert!(
                ui.with_pane_ui(pane_key, |ui| match ui.visible_mode() {
                    Some(mode) => mode.with_screen(|screen| ptr::eq(screen, pane.base())),
                    None => ptr::eq(pane.base(), pane.base()),
                })
                .unwrap(),
                "an empty stack shows the base screen"
            );
        });

        // When: the previous mode finishes initialization.
        let previous_id = insert_mode();
        let previous_state = TestMode::new(Some(Box::default()));
        let previous_state = Modes::new(ui)
            .with_mode(previous_id, |context| context.install_state(previous_state, false))
            .expect("previous mode disappeared during state installation");
        let previous_screen = ptr::from_ref(
            previous_state
                .borrow()
                .screen()
                .as_deref()
                .unwrap(),
        );
        drop(previous_state);
        mark_mode_initialized(ui, previous_id);
        {
            assert!(
                fixture
                    .visible_screens()
                    .read(pane_key, |screen| ptr::eq(screen, previous_screen))
                    .unwrap(),
                "the initialized mode is visible"
            );
        }

        // When: a new top mode starts initialization, then finishes and is popped.
        let initializing_id = insert_mode();
        let initializing_state = TestMode::new(Some(Box::default()));
        let initializing_state = Modes::new(ui)
            .with_mode(initializing_id, |context| context.install_state(initializing_state, false))
            .expect("initializing mode disappeared during state installation");
        let initializing_screen = ptr::from_ref(
            initializing_state
                .borrow()
                .screen()
                .as_deref()
                .unwrap(),
        );
        drop(initializing_state);
        {
            assert!(
                fixture
                    .visible_screens()
                    .read(pane_key, |screen| ptr::eq(screen, previous_screen))
                    .unwrap(),
                "initialization keeps the previous screen visible"
            );
            mark_mode_initialized(ui, initializing_id);
            assert!(
                fixture
                    .visible_screens()
                    .read(pane_key, |screen| ptr::eq(screen, initializing_screen))
                    .unwrap(),
                "the top initialized mode is visible"
            );

            let removed_initializing_id = ui
                .with_pane_ui_mut(pane_key, |ui| ui.remove_mode_from_stack(0))
                .unwrap();
            assert_eq!(removed_initializing_id, initializing_id);
            assert!(
                fixture
                    .visible_screens()
                    .read(pane_key, |screen| ptr::eq(screen, previous_screen))
                    .unwrap(),
                "popping the top mode restores the previous screen"
            );
            drop(
                ui.with_pane_ui_mut(pane_key, |ui| ui.take_mode_entry(removed_initializing_id))
                    .unwrap(),
            );

            let removed_previous_id = ui
                .with_pane_ui_mut(pane_key, |ui| ui.remove_mode_from_stack(0))
                .unwrap();
            assert_eq!(removed_previous_id, previous_id);
            assert!(
                mux.with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(pane_key)
                        .unwrap();
                    ui.with_pane_ui(pane_key, |ui| match ui.visible_mode() {
                        Some(mode) => mode.with_screen(|screen| ptr::eq(screen, pane.base())),
                        None => ptr::eq(pane.base(), pane.base()),
                    })
                    .unwrap()
                }),
                "popping the last mode restores the base screen"
            );
            drop(
                ui.with_pane_ui_mut(pane_key, |ui| ui.take_mode_entry(removed_previous_id))
                    .unwrap(),
            );
        }
        let pane = mux.with_registry_mut(|registry| {
            model_registry::unpin_pane(registry, pane_key).expect("failed to release test pane pin");
            model_registry::remove_pane(registry, pane_key).expect("pane removal failed")
        });
        let pane_uis = ui.panes();
        drop(pane_uis.take(pane_key));
        drop(pane);
    }
}

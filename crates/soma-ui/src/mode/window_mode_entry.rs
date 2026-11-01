use soma_deadline::deadline_owner::ModeInstance;
use soma_kernel::model_key::PaneKey;
use soma_mux::window::pane::Pane;

use crate::mode::descriptor::WindowModeDescriptor;
use crate::mode::id::ModeId;
use crate::mode::kind::ModeKind;
use crate::mode::state::mode_state::ModeState;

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

/// Builds mode entries and exposes initialization steps and retained state to fixtures.
#[cfg(test)]
pub mod test_hooks {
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
    use soma_emulator::screen::default_cursor::CursorStyle;
    use soma_emulator::screen::screen::{Screen, ScreenMode};
    use soma_format::format_tree::FormatTree;
    use soma_kernel::geometry::Size;
    use soma_mux::window::panes::Panes;
    use soma_mux::window::{WINDOW_PANE_COPY_MODE, WINDOW_PANE_NO_MODE, WINDOW_PANE_VIEW_MODE};

    use super::*;
    use crate::mode::clock::clock_mode::{ClockMode, WINDOW_CLOCK_MODE};
    use crate::mode::copy::mode::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};
    use crate::mode::descriptor::ModeInitArgs;
    use crate::mode::modes::Modes;
    use crate::mode::state::mode_state_screen::ModeStateScreen;
    use crate::mode::test_fixtures::{clock_state, install_mode_screen};
    use crate::test_fixtures;
    use crate::test_fixtures::set_cursor_style;
    use crate::ui_borrow::UiBorrow;

    /// A registered pane in a window, as required by format defaults.
    fn mode_pane(ui: UiBorrow<'_>) -> PaneKey {
        let pane = test_fixtures::pane(ui, Size::default());
        ui.mux()
            .with_registry_and_screens_mut(|_, screens| {
                let pane = screens
                    .get_mut(pane)
                    .unwrap();
                set_cursor_style(pane.base_mut(), CursorStyle::Block);
            });
        pane
    }
    use std::ptr;

    use bstr::BString;

    use crate::test_fixtures::UiFixture;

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
                        (&WINDOW_CLOCK_MODE, WINDOW_PANE_NO_MODE),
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
            screen.init(
                fixture
                    .borrow()
                    .screen_resources(),
                1,
                1,
                0,
            );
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
                    screen.init(
                        fixture
                            .borrow()
                            .screen_resources(),
                        1,
                        1,
                        0,
                    );
                    set_cursor_style(&mut screen, CursorStyle::Underline);
                    let (state, _) = ModeState::new(clock_state(current, Box::new(screen)), false);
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
        use crate::mode::mode_ctx::ModeCtx;

        /// Given a newly installed mode, when its command prefix changes, then identity and screen stay intact.
        #[test]
        fn changing_prefix_preserves_mode_identity_and_visible_screen() {
            // Given
            let fixture = UiFixture::new();
            let ui = fixture.borrow();
            let pane = mode_pane(fixture.borrow());
            let mut screen = Screen::default();
            screen.init(ui.screen_resources(), 1, 1, 0);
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
        screen.init(ui.screen_resources(), 1, 1, 0);
        set_cursor_style(&mut screen, CursorStyle::Bar);
        screen.set_mode(ScreenMode::BRACKET_PASTE);
        let mode = install_mode_screen(ui, pane, screen);

        // When / Then
        let mut tree = FormatTree::new_with_defaults(ui.formats(), None, None, None, None, Some(pane));
        assert_eq!(tree.expand(b"#{cursor_shape},#{bracket_paste_flag}"), BString::from("bar,1"));
        ui.with_pane_ui_mut(pane, |pane| {
            assert_eq!(pane.remove_mode_from_stack(0), mode);
            drop(pane.take_mode_entry(mode));
        });
        let mut tree = FormatTree::new_with_defaults(ui.formats(), None, None, None, None, Some(pane));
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
        screen.init(ui.screen_resources(), 1, 1, 0);
        set_cursor_style(&mut screen, CursorStyle::Bar);
        let mode = install_mode_screen(ui, pane, screen);
        let state = Modes::new(ui)
            .with_mode(mode, |context| context.state::<ClockMode>())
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
            state.read_screen(Screen::cursor_style),
            style,
            "the shared mode borrow remains live beside the read"
        );
    }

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

    /// The view initializer installs its state before returning, so a format query made while the entry is still
    /// initializing already reads the copy-mode formats from that state.
    #[test]
    fn mode_init_installs_state_before_reentrant_format_query() {
        use crate::mode::copy::mode::window_copy_view_init;

        let fixture = UiFixture::new();
        test_fixtures::install_non_command_defaults(
            fixture
                .borrow()
                .mux()
                .globals(),
        );
        let ui = fixture.borrow();
        let mux = ui.mux();
        let pane_key = test_fixtures::pane(
            ui,
            Size {
                width: 80,
                height: 24,
            },
        );
        let instance = ui.new_mode_instance();
        let entry = mux.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .unwrap();
            WindowModeEntry::new(pane, None, &WINDOW_VIEW_MODE, instance)
        });
        let id = ui
            .with_pane_ui_mut(pane_key, |ui| ui.insert_mode_entry(0, entry))
            .unwrap();
        let expanded = Modes::new(ui)
            .with_mode(id, |context| {
                let initialized = window_copy_view_init(
                    context,
                    ModeInitArgs {
                        item: None,
                        target: None,
                        arguments: None,
                    },
                );
                assert!(initialized);
                // The entry has not finished initialization yet; the copy-mode formats must already find its state.
                let mut tree = FormatTree::new_with_defaults(
                    context
                        .input()
                        .formats(),
                    None,
                    None,
                    None,
                    None,
                    Some(pane_key),
                );
                tree.expand(b"#{search_present}")
            })
            .expect("initializing mode disappeared");
        assert_eq!(expanded, "0");

        assert!(
            Modes::new(ui)
                .release_current(pane_key)
                .is_some()
        );
    }

    /// Given a mode stack, only initialized entries replace the base screen in stack order.
    #[test]
    fn pane_screen_uses_only_initialized_modes_in_stack_order() {
        use crate::test_fixtures;
        // Given
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let mux = ui.mux();
        let pane_key = test_fixtures::pane(ui, Size::default());
        let insert_mode = || {
            let instance = ui.new_mode_instance();
            let entry = mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .unwrap();
                WindowModeEntry::new(pane, None, &WINDOW_CLOCK_MODE, instance)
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
        let previous_state = clock_state(previous_id, Box::default());
        let previous_state = Modes::new(ui)
            .with_mode(previous_id, |context| context.install_state(previous_state, false))
            .expect("previous mode disappeared during state installation");
        let previous_screen = previous_state
            .borrow()
            .read_screen(ptr::from_ref);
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
        let initializing_state = clock_state(initializing_id, Box::default());
        let initializing_state = Modes::new(ui)
            .with_mode(initializing_id, |context| context.install_state(initializing_state, false))
            .expect("initializing mode disappeared during state installation");
        let initializing_screen = initializing_state
            .borrow()
            .read_screen(ptr::from_ref);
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
        let panes = Panes::new(mux);
        panes.detach_destroyed_pane(pane_key);
        panes.finish_pane_destroy(pane_key);
        let pane = panes
            .take_reclaimable_pane(pane_key)
            .expect("pane removal failed");
        let pane_uis = ui.panes();
        drop(pane_uis.take(pane_key));
        drop(pane);
    }
}

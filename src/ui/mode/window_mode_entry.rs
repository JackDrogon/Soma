use crate::kernel::model_key::PaneKey;
use crate::mux::window::Pane;
use crate::runtime::ModeInstance;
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
    pub(in crate::ui) fn state(&self) -> &ModeState {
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

#[cfg(test)]
mod tests {
    use super::super::test_support::mode_pane;
    use super::*;
    use crate::emulator::screen::{CursorStyle, Screen, ScreenMode};
    use crate::mux::window::test_support::{TEST_MODE_DESCRIPTOR, TestMode, install_mode_screen};
    use crate::mux::window::{WINDOW_PANE_COPY_MODE, WINDOW_PANE_NO_MODE, WINDOW_PANE_VIEW_MODE, test_support};
    use crate::ui::mode::Modes;
    use crate::ui::mode::copy::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};
    use bstr::BString;
    use std::ptr;

    mod classification {
        use super::*;

        /// Given mode descriptors in stack order, when queried, then only the current copy or view mode counts.
        #[test]
        fn current_descriptor_selects_copy_view_or_no_mode() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = mode_pane(&core);
            core.ui_borrow()
                .with_pane_ui_mut(key, |pane| {
                    assert_eq!(pane.mode(), WINDOW_PANE_NO_MODE);
                    for (descriptor, expected) in [
                        (&WINDOW_COPY_MODE, WINDOW_PANE_COPY_MODE),
                        (&WINDOW_VIEW_MODE, WINDOW_PANE_VIEW_MODE),
                        (TEST_MODE_DESCRIPTOR.descriptor(), WINDOW_PANE_NO_MODE),
                    ] {
                        // When
                        let entry = core
                            .mux_borrow()
                            .with_registry(|registry| {
                                WindowModeEntry::new(
                                    registry
                                        .pane(key)
                                        .unwrap(),
                                    None,
                                    descriptor,
                                    core.ui_borrow()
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
            let core = crate::app::core::test_support::test_core();
            let key = mode_pane(&core);
            let mut screen = Screen::default();
            screen.set_cursor_style(CursorStyle::Bar);
            let previous = install_mode_screen(&core, key, screen);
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
                        &WINDOW_VIEW_MODE,
                        instance,
                    )
                });
            core.ui_borrow()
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
                    screen.set_cursor_style(CursorStyle::Underline);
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
            let core = crate::app::core::test_support::test_core();
            let ui = core.ui_borrow();
            let pane = mode_pane(&core);
            let mut screen = Screen::default();
            screen.set_cursor_style(CursorStyle::Bar);
            let mode = install_mode_screen(&core, pane, screen);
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
        let core = crate::app::core::test_support::test_core();
        let pane = mode_pane(&core);
        let mut screen = Screen::default();
        screen.set_cursor_style(CursorStyle::Bar);
        screen.set_mode(ScreenMode::BRACKET_PASTE);
        let mode = install_mode_screen(&core, pane, screen);

        // When / Then
        let mut tree = crate::format::FormatTree::new_with_defaults(
            core.format_borrow(),
            None,
            None,
            None,
            None,
            Some(pane),
        );
        assert_eq!(tree.expand(b"#{cursor_shape},#{bracket_paste_flag}"), BString::from("bar,1"));
        core.ui_borrow()
            .with_pane_ui_mut(pane, |pane| {
                assert_eq!(pane.remove_mode_from_stack(0), mode);
                drop(pane.take_mode_entry(mode));
            });
        let mut tree = crate::format::FormatTree::new_with_defaults(
            core.format_borrow(),
            None,
            None,
            None,
            None,
            Some(pane),
        );
        assert_eq!(tree.expand(b"#{cursor_shape},#{bracket_paste_flag}"), BString::from("block,0"));
    }

    /// Given a shared mode-state borrow, reading the visible screen takes another shared borrow.
    #[test]
    fn visible_screen_reads_beside_a_shared_mode_borrow() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let pane = mode_pane(&core);
        let mut screen = Screen::default();
        screen.set_cursor_style(CursorStyle::Bar);
        let mode = install_mode_screen(&core, pane, screen);
        let state = Modes::new(core.ui_borrow())
            .with_mode(mode, |context| context.state::<TestMode>())
            .unwrap();
        let state = state.borrow();

        // When / Then
        let style = core
            .ui_borrow()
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

    #[test]
    fn mode_init_installs_state_before_reentrant_format_query() {
        test_support::mode_init_installs_state_before_reentrant_format_query();
    }

    #[test]
    fn self_removing_mode_keeps_nested_dispatch_and_teardown_order() {
        test_support::self_removing_mode_keeps_nested_dispatch_and_teardown_order();
    }

    #[test]
    fn pane_screen_uses_only_initialized_modes_in_stack_order() {
        test_support::pane_screen_uses_only_initialized_modes_in_stack_order();
    }
}

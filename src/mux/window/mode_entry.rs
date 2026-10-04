use super::*;

pub(crate) struct WindowModeEntry {
    id: ModeId,
    source_pane: Option<PaneKey>,
    mode: &'static WindowModeDescriptor,
    state: Option<ModeState>,
    initialized: bool,
    removed: bool,
    dispatch_depth: usize,
    prefix: u32,
    kill: i32,
}

impl WindowModeEntry {
    pub(super) fn new(
        pane: &Pane,
        source_pane: Option<&Pane>,
        descriptor: &'static WindowModeDescriptor,
        instance: ModeInstance,
    ) -> Box<Self> {
        Box::new(Self {
            id: ModeId {
                pane: pane.model_key(),
                instance,
            },
            source_pane: source_pane.map(Pane::model_key),
            mode: descriptor,
            state: None,
            initialized: false,
            removed: false,
            dispatch_depth: 0,
            prefix: 1,
            kill: 0,
        })
    }

    #[inline]
    pub(crate) fn id(&self) -> ModeId {
        self.id
    }

    pub(super) fn source_pane(&self) -> Option<PaneKey> {
        self.source_pane
    }

    pub(super) fn descriptor(&self) -> &'static WindowModeDescriptor {
        self.mode
    }

    pub(super) fn state(&self) -> &ModeState {
        self.state
            .as_ref()
            .expect("mode state is absent")
    }

    /// An initializing entry already identifies the current mode, but cannot supply its visible screen yet.
    pub(super) fn visible_state(&self) -> Option<&ModeState> {
        self.initialized
            .then(|| self.state())
    }

    pub(super) fn install_state(&mut self, state: ModeState) {
        self.state = Some(state);
    }

    pub(super) fn finish_initialization(&mut self) {
        self.initialized = true;
    }

    pub(super) fn prefix(&self) -> u32 {
        self.prefix
    }

    pub(super) fn set_prefix(&mut self, prefix: u32) {
        self.prefix = prefix;
    }

    pub(super) fn enter_dispatch(&mut self) {
        self.dispatch_depth += 1;
    }

    /// Removed entries remain owned until the outermost callback has returned.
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

    pub(super) fn set_kill_count(&mut self, kill: i32) {
        self.kill = kill;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::window::test_support::install_mode_screen;
    use crate::terminal::screen::CursorStyle;

    mod classification {
        use super::*;

        /// Given mode descriptors in stack order, when queried, then only the current copy or view mode counts.
        #[test]
        fn current_descriptor_selects_copy_view_or_no_mode() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = mode_pane(&core);
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                assert_eq!(pane.mode(), WINDOW_PANE_NO_MODE);
                for (descriptor, expected) in [
                    (&WINDOW_COPY_MODE, WINDOW_PANE_COPY_MODE),
                    (&WINDOW_VIEW_MODE, WINDOW_PANE_VIEW_MODE),
                    (&crate::mux::window::tests::TEST_MODE_DESCRIPTOR, WINDOW_PANE_NO_MODE),
                ] {
                    // When
                    let entry = WindowModeEntry::new(pane, None, descriptor, core.new_mode_instance());
                    pane.insert_mode_entry(0, entry);
                    // Then
                    assert_eq!(pane.mode(), expected, "{:?}", descriptor.name);
                }
            });
        }
    }

    /// A registered pane in a window, as required by format defaults.
    fn mode_pane(core: &CoreState) -> PaneKey {
        let pane = test_support::pane(core, crate::geometry::Size::default());
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane)
                .unwrap();
            pane.base_mut()
                .set_cursor_style(CursorStyle::Block);
        });
        pane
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
            let instance = core.new_mode_instance();
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                let entry = WindowModeEntry::new(pane, None, &WINDOW_VIEW_MODE, instance);
                let current = pane.insert_mode_entry(0, entry);
                assert!(ptr::eq(
                    pane.current_mode_descriptor()
                        .unwrap(),
                    &WINDOW_VIEW_MODE
                ));
                assert_eq!(pane.with_screen(|screen| screen.cursor_style()), CursorStyle::Bar);

                // When
                let mut screen = Screen::default();
                screen.set_cursor_style(CursorStyle::Underline);
                let (state, _) = ModeState::new(
                    crate::mux::window::tests::TestMode {
                        screen: Some(Box::new(screen)),
                    },
                    false,
                );
                pane.mode_entry_mut(current)
                    .unwrap()
                    .install_state(state);

                // Then
                assert_eq!(pane.with_screen(|screen| screen.cursor_style()), CursorStyle::Bar);

                // When / Then
                pane.mode_entry_mut(current)
                    .unwrap()
                    .finish_initialization();
                assert_eq!(pane.with_screen(|screen| screen.cursor_style()), CursorStyle::Underline);
                assert_eq!(pane.remove_mode_from_stack(0), current);
                drop(pane.take_mode_entry(current));
                assert_eq!(pane.current_mode_id(), Some(previous));
                assert_eq!(pane.with_screen(|screen| screen.cursor_style()), CursorStyle::Bar);
            });
        }
    }

    mod command_prefix {
        use super::*;

        /// Given a newly installed mode, when its command prefix changes, then identity and screen stay intact.
        #[test]
        fn changing_prefix_preserves_mode_identity_and_visible_screen() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = mode_pane(&core);
            let mut screen = Screen::default();
            screen.set_cursor_style(CursorStyle::Bar);
            let mode = install_mode_screen(&core, pane, screen);
            let context = ModeCtx::new(&core, mode);
            assert_eq!(context.prefix(), 1);
            assert_eq!(context.source_pane_key(), None);

            // When
            context.set_prefix(7);

            // Then
            assert_eq!(context.prefix(), 7);
            assert_eq!(context.id(), mode);
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                assert_eq!(pane.current_mode_id(), Some(mode));
                assert_eq!(pane.with_screen(|screen| screen.cursor_style()), CursorStyle::Bar);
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
        let mut tree = crate::format::FormatTree::new_with_defaults(&core, None, None, None, None, Some(pane));
        assert_eq!(tree.expand(b"#{cursor_shape},#{bracket_paste_flag}"), BString::from("bar,1"));
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane)
                .unwrap();
            assert_eq!(pane.remove_mode_from_stack(0), mode);
            drop(pane.take_mode_entry(mode));
        });
        let mut tree = crate::format::FormatTree::new_with_defaults(&core, None, None, None, None, Some(pane));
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
        let state = core
            .modes()
            .with_mode(mode, |context| context.state::<crate::mux::window::tests::TestMode>())
            .unwrap();
        let state = state.borrow();

        // When / Then
        let style = core.with_registry(|registry| {
            registry
                .pane(pane)
                .unwrap()
                .with_screen(|screen| screen.cursor_style())
        });
        assert_eq!(style, CursorStyle::Bar);
        assert_eq!(
            state
                .screen
                .as_deref()
                .unwrap()
                .cursor_style(),
            style,
            "the shared mode borrow remains live beside the read"
        );
    }

    #[test]
    fn mode_init_installs_state_before_reentrant_format_query() {
        crate::mux::window::tests::mode_init_installs_state_before_reentrant_format_query();
    }

    #[test]
    fn self_removing_mode_keeps_nested_dispatch_and_teardown_order() {
        crate::mux::window::tests::self_removing_mode_keeps_nested_dispatch_and_teardown_order();
    }

    #[test]
    fn pane_screen_uses_only_initialized_modes_in_stack_order() {
        crate::mux::window::tests::pane_screen_uses_only_initialized_modes_in_stack_order();
    }
}

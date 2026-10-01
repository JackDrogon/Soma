use super::*;

pub fn window_update_focus(core: &CoreState, key: Option<WindowKey>) {
    let active = core.with_registry(|registry| {
        let window = registry.window_storage(key?)?;
        crate::log_debug!(
            "window_update_focus: @{}",
            window
                .id
                .get()
        );
        window.active_key()
    });
    window_pane_update_focus(core, active);
}

pub fn window_pane_update_focus(core: &CoreState, key: Option<PaneKey>) {
    let Some(key) = key else { return };
    let change = core.with_registry(|registry| {
        let pane = registry.pane(key)?;
        if pane
            .flags
            .contains(PaneFlags::EXITED)
        {
            return None;
        }
        let focused = pane.should_focus(registry);
        if pane
            .flags
            .contains(PaneFlags::FOCUSED)
            == focused
        {
            crate::log_debug!(
                "window_pane_update_focus: %{} focus unchanged",
                pane.id
                    .get()
            );
            return None;
        }
        crate::log_debug!(
            "window_pane_update_focus: %{} focus {}",
            pane.id
                .get(),
            if focused { "in" } else { "out" }
        );
        Some((
            focused,
            pane.window_key()
                .expect("focus pane has a window"),
        ))
    });
    let Some((focused, window)) = change else { return };
    core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(key)
            .expect("focus pane disappeared");
        if pane
            .base()
            .mode
            .contains(ScreenMode::FOCUS_EVENTS)
        {
            // This only queues endpoint bytes; it does not dispatch pane or mode callbacks.
            pane.write(if focused { b"\x1B[I" } else { b"\x1B[O" });
        }
    });
    let payload = pane_notification_data(core, key, window);
    core.events()
        .fire(if focused {
            Notification::PaneFocusIn(payload)
        } else {
            Notification::PaneFocusOut(payload)
        });
    // Focus hooks see the old flag, matching tmux; commit only after the event sink returns.
    core.with_registry_mut(|registry| {
        if let Some(pane) = registry.pane_mut(key) {
            pane.flags
                .set(PaneFlags::FOCUSED, focused);
        }
    });
}

pub fn window_redraw_active_switch(core: &CoreState, window_key: WindowKey, key: PaneKey) {
    let selection = core.with_registry(|registry| {
        let window = registry
            .window_storage(window_key)
            .expect("incoming pane window disappeared");
        let pane = registry
            .pane(key)
            .expect("incoming pane disappeared");
        let active = window.active_key();
        if window
            .modal_key()
            .is_some_and(|modal| modal != key)
            || active == Some(key)
        {
            return None;
        }
        Some((active, pane.is_floating(&window.layout)))
    });
    let Some((active, floating)) = selection else { return };
    core.with_registry_mut(|registry| {
        registry
            .pane_mut(key)
            .expect("incoming pane disappeared")
            .redraw_active_style()
    });
    if floating {
        core.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("incoming pane window disappeared")
                .move_pane_in_z_order(key, 0);
        });
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(key)
                .expect("incoming pane disappeared")
                .flags
                .insert(PaneFlags::REDRAW)
        });
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("incoming pane window disappeared");
            redraw_invalidate_scene(window);
        });
    }
    if let Some(active) = active {
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(active)
                .expect("active pane disappeared")
                .redraw_active_style()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell as Flag;

    mod notifications {
        use super::*;

        /// A registered, pinned window with one focused pane and no attached client.
        fn focused_pane(core: &CoreState) -> PaneKey {
            core.with_registry_mut(|registry| {
                let mut window = Box::new(window_empty());
                window.model = Some(core.handle());
                window
                    .layout
                    .model = Some(core.handle());
                let window = WindowRegistryMut::new(registry).create_window(window);
                registry
                    .pin_window(window)
                    .unwrap();
                let mut pane = Box::new(Pane::empty());
                pane.model = Some(core.handle());
                pane.window = Some(window);
                pane.flags
                    .insert(PaneFlags::FOCUSED);
                let pane = PaneRecordsMut::new(registry).create_pane(pane);
                let parent = registry
                    .window_mut(window)
                    .unwrap();
                parent
                    .panes
                    .push(pane);
                parent.active = Some(pane);
                pane
            })
        }

        /// Given a focused pane without a client, when focus changes, then sinks see the old flag before commit.
        #[test]
        fn sinks_see_the_old_flag_and_can_reenter_the_registry() {
            // Given
            let core = crate::app::core::test_core();
            let pane = focused_pane(&core);
            let observed = Rc::new(Flag::new(false));
            let seen = Rc::clone(&observed);
            let sink = core
                .events()
                .add_sink(b"pane-focus-out", move |context| {
                    context
                        .core()
                        .with_registry(|registry| {
                            seen.set(
                                registry
                                    .pane(pane)
                                    .unwrap()
                                    .flags
                                    .contains(PaneFlags::FOCUSED),
                            );
                        });
                });

            // When
            window_pane_update_focus(&core, Some(pane));

            // Then
            assert!(observed.get(), "the sink must observe the pre-notification focus flag");
            core.with_registry(|registry| {
                assert!(
                    !registry
                        .pane(pane)
                        .unwrap()
                        .flags
                        .contains(PaneFlags::FOCUSED)
                );
            });
            core.events()
                .remove_sink(sink);
        }

        /// Given an absent or exited pane, when focus is updated, then no notification or flag change occurs.
        #[test]
        fn absent_and_exited_panes_leave_focus_unchanged() {
            // Given
            let core = crate::app::core::test_core();
            let pane = focused_pane(&core);
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .flags
                    .insert(PaneFlags::EXITED)
            });

            // When
            window_update_focus(&core, None);
            window_pane_update_focus(&core, None);
            window_pane_update_focus(&core, Some(pane));

            // Then
            core.with_registry(|registry| {
                assert!(
                    registry
                        .pane(pane)
                        .unwrap()
                        .flags
                        .contains(PaneFlags::FOCUSED)
                );
            });
        }
    }
}

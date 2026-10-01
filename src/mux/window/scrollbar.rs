use super::*;

pub(crate) fn window_pane_handle_scrollbar_due(core: &CoreState, key: PaneKey, due: DueDeadline) {
    if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneScrollbar {
        return;
    }
    core.with_registry_mut(|registry| {
        if let Some(pane) = registry.pane_mut(key) {
            pane.sb_auto_hover = 0;
        }
    });
    window_pane_scrollbar_hide(core, key);
}

impl Window {
    pub(crate) fn scrollbar_auto_hides(&self) -> bool {
        self.sb == PANE_SCROLLBARS_MODAL || self.sb == PANE_SCROLLBARS_AUTOHIDE
    }
}

pub fn window_pane_scrollbar_overlay_visible(core: &CoreState, pane: &Pane, window: &Window) -> i32 {
    core.with_registry(|registry| {
        pane.scrollbar_overlay(window, registry) && pane.scrollbar_visible(window, registry)
    }) as i32
}

pub fn window_pane_scrollbar_redraw(core: &CoreState, key: PaneKey) {
    let (visible, overlay) = core.with_registry(|registry| {
        let pane = registry
            .pane(key)
            .expect("scrollbar pane disappeared");
        let window = registry
            .window_storage(
                pane.window_key()
                    .expect("pane has no window"),
            )
            .expect("pane window disappeared");
        (pane.scrollbar_visible(window, registry), pane.scrollbar_overlay(window, registry))
    });
    if !visible {
        return;
    }
    core.with_registry_mut(|registry| {
        registry
            .pane_mut(key)
            .expect("scrollbar pane disappeared")
            .mark_scrollbar_redraw(overlay)
    });
}

fn window_pane_scrollbar_redraw_visibility(core: &CoreState, key: PaneKey) {
    let window_key = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(key)
            .expect("scrollbar pane disappeared");
        pane.flags
            .insert(PaneFlags::REDRAW);
        let window_key = pane
            .window_key()
            .expect("pane has no window");
        let window = registry
            .window_mut(window_key)
            .expect("pane window disappeared");
        redraw_invalidate_scene(window);
        window_key
    });
    crate::app::server_actions::ServerActions::new(core).redraw_window(window_key);
}

pub fn window_pane_scrollbar_overlay(core: &CoreState, pane: &Pane, window: &Window) -> i32 {
    core.with_registry(|registry| pane.scrollbar_overlay(window, registry)) as i32
}

pub fn window_pane_scrollbar_visible(core: &CoreState, pane: &Pane, window: &Window) -> i32 {
    core.with_registry(|registry| pane.scrollbar_visible(window, registry)) as i32
}

pub fn window_pane_scrollbar_start_timer(core: &CoreState, key: PaneKey) {
    let timer = core.with_registry(|registry| {
        let pane = registry.pane(key)?;
        let window_key = pane
            .window_key()
            .expect("pane has no window");
        let window = registry
            .window_storage(window_key)
            .expect("pane window disappeared");
        if !window.scrollbar_auto_hides() || pane.sb_auto_visible == 0 {
            return None;
        }
        Some((OptionOwner::Window(window_key), pane.scrollbar_deadline_order()))
    });
    let Some((window_owner, deadline_order)) = timer else {
        return;
    };
    let delay_milliseconds = option_number(core, window_owner, b"pane-scrollbars-timeout") as u32;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(u64::from(delay_milliseconds));
    if core
        .try_arm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar, deadline_order, deadline)
        .is_err()
    {
        crate::fatalx!("out of memory");
    }
}

pub fn window_pane_scrollbar_show(core: &CoreState, key: PaneKey, start_timer: bool) {
    let eligible = core.with_registry(|registry| {
        let pane = registry
            .pane(key)
            .expect("scrollbar pane disappeared");
        let window = registry
            .window_storage(
                pane.window_key()
                    .expect("pane has no window"),
            )
            .expect("pane window disappeared");
        window.scrollbar_auto_hides() && pane.shows_scrollbar(window, registry)
    });
    if !eligible {
        return;
    }
    let changed = core.with_registry_mut(|registry| {
        registry
            .pane_mut(key)
            .expect("scrollbar pane disappeared")
            .set_scrollbar_visible(true)
    });
    core.disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar);
    if start_timer {
        window_pane_scrollbar_start_timer(core, key);
    }
    if changed {
        window_pane_scrollbar_redraw_visibility(core, key);
    }
}

pub fn window_pane_scrollbar_hide(core: &CoreState, key: PaneKey) {
    core.disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar);
    let changed = core.with_registry_mut(|registry| {
        registry
            .pane_mut(key)
            .is_some_and(|pane| pane.set_scrollbar_visible(false))
    });
    if !changed {
        return;
    }
    window_pane_scrollbar_redraw_visibility(core, key);
}

#[cfg(test)]
mod tests {
    use super::*;

    mod visibility {
        use super::*;

        /// Given reserved and auto-hidden scrollbar policies, when queried through borrowed panes,
        /// then reservation, overlay eligibility and current visibility remain distinct.
        #[test]
        fn borrowed_queries_preserve_scrollbar_policies() {
            // Given
            let core = crate::app::core::test_core();
            let mut window = window_empty();
            let mut pane = Pane::empty();
            let cases = [
                (PANE_SCROLLBARS_ALWAYS, 0, (1, 0, 1, 0)),
                (PANE_SCROLLBARS_AUTOHIDE, 0, (0, 1, 0, 0)),
                (PANE_SCROLLBARS_AUTOHIDE, 1, (0, 1, 1, 1)),
                (PANE_SCROLLBARS_MODAL, 1, (0, 0, 0, 0)),
            ];

            for (policy, visible, expected) in cases {
                window.sb = policy;
                pane.sb_auto_visible = visible;
                // When
                let actual = (
                    core.with_registry(|registry| pane.reserves_scrollbar(&window, registry)) as i32,
                    window_pane_scrollbar_overlay(&core, &pane, &window),
                    window_pane_scrollbar_visible(&core, &pane, &window),
                    window_pane_scrollbar_overlay_visible(&core, &pane, &window),
                );
                // Then
                assert_eq!(actual, expected, "policy={policy}, visible={visible}");
            }
        }
    }
}

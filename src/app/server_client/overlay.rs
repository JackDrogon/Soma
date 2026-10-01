use super::*;

pub fn server_client_set_overlay(core: &CoreState, client_key: ClientKey, delay: u32, overlay: Box<PopupState>) {
    let owner = DeadlineOwner::Client(client_key);
    server_client_clear_overlay(core, client_key);
    core.disarm(owner, DeadlineKind::ClientOverlay);
    if delay != 0 {
        let order = core.with_registry(|registry| {
            registry
                .client(client_key)
                .expect("overlay client disappeared")
                .overlay_deadline_order
                .expect("client missing overlay deadline order")
        });
        core.try_arm(
            owner,
            DeadlineKind::ClientOverlay,
            order,
            Instant::now() + Duration::from_millis(u64::from(delay)),
        )
        .unwrap_or_else(|_| crate::fatalx!("client overlay deadline registration failed"));
    }
    let window = core.with_registry_mut(|registry| {
        registry
            .client_mut(client_key)
            .expect("overlay client disappeared")
            .overlay = Some(overlay);
        registry
            .client_current_window(client_key)
            .and_then(|window| window.key)
    });
    window_update_focus(core, window);
    core.with_registry_mut(|registry| {
        registry
            .client_mut(client_key)
            .expect("overlay client disappeared")
            .request_redraw();
    });
}
pub fn server_client_clear_overlay(core: &CoreState, client_key: ClientKey) {
    let has_overlay = core.with_registry(|registry| {
        registry
            .client(client_key)
            .is_some_and(Client::has_overlay)
    });
    if !has_overlay {
        return;
    }
    core.disarm(DeadlineOwner::Client(client_key), DeadlineKind::ClientOverlay);
    let overlay = core.with_registry_mut(|registry| {
        registry
            .client_mut(client_key)
            .expect("overlay client disappeared")
            .overlay
            .take()
            .expect("client overlay disappeared while clearing")
    });
    overlay.close(core);
    let window = core.with_registry_mut(|registry| {
        registry
            .client_mut(client_key)
            .expect("overlay client disappeared")
            .tty
            .flags
            .remove(TtyFlags::FREEZE | TtyFlags::NO_CURSOR);
        registry
            .client_current_window(client_key)
            .and_then(|window| window.key)
    });
    window_update_focus(core, window);
    core.with_registry_mut(|registry| {
        registry
            .client_mut(client_key)
            .expect("overlay client disappeared")
            .request_redraw();
    });
}

/// Draws the current popup after the registry borrow ends, allowing its style expansion to re-enter.
pub(crate) fn server_client_draw_overlay(core: &CoreState, key: ClientKey) {
    PopupState::draw(core, key);
}

#[cfg(test)]
mod tests {
    use super::*;

    mod drawing {
        use super::*;

        /// Given a client without an overlay, when drawn or cleared, then its redraw flags stay unchanged.
        #[test]
        fn absent_overlay_does_not_request_redraw() {
            // Given
            let core = crate::app::core::test_core();
            let key = crate::control::test_support::queued_client(&core);

            // When
            server_client_draw_overlay(&core, key);
            server_client_clear_overlay(&core, key);

            // Then
            assert_eq!(
                core.with_registry(|registry| registry
                    .client(key)
                    .unwrap()
                    .flags),
                ClientFlags::empty()
            );
        }
    }
}

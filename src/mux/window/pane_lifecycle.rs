use super::*;

pub(crate) fn window_pane_destroy_ready(pane: &Pane) -> bool {
    pane.is_destroy_ready()
}

pub(crate) fn window_pane_remove_ref(core: &CoreState, key: PaneKey, source: &[u8]) {
    Panes::new(core).release_pane(key, source);
}

pub fn window_lost_pane(
    core: &CoreState,
    window_key: WindowKey,
    pane_key: PaneKey,
    previous_key: Option<PaneKey>,
    next_key: Option<PaneKey>,
) {
    core.with_registry(|registry| {
        let window = registry
            .window_storage(window_key)
            .expect("lost pane window disappeared");
        let pane = registry
            .pane(pane_key)
            .expect("lost pane disappeared");
        crate::log_debug!(
            "window_lost_pane: @{} pane %{}",
            window
                .id
                .get(),
            pane.id
                .get()
        );
    });
    if marked_pane_state(core).pane_key() == Some(pane_key) {
        server_clear_marked(core);
    }
    let active = core.with_registry_mut(|registry| {
        PaneRecordsMut::new(registry).lose_pane(window_key, pane_key, previous_key, next_key)
    });
    if let Some(active) = active {
        window_fire_pane_changed(core, window_key, active, Some(pane_key));
        window_update_focus(core, Some(window_key));
    }
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("lost pane window disappeared");
        redraw_invalidate_scene(window);
    });
}

pub fn window_remove_pane(core: &CoreState, window_key: WindowKey, key: PaneKey) {
    let (previous, next) = core.with_registry(|registry| {
        let pane = registry
            .pane(key)
            .expect("removed pane disappeared");
        let window = registry
            .window_storage(
                pane.window_key()
                    .expect("removed pane has no window"),
            )
            .expect("pane parent disappeared");
        (
            window.ordered_pane_neighbor(&window.panes, key, false),
            window.ordered_pane_neighbor(&window.panes, key, true),
        )
    });
    window_lost_pane(core, window_key, key, previous, next);
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("removed pane window disappeared");
        window
            .panes
            .retain(|pane| *pane != key);
        window
            .z_order
            .retain(|pane| *pane != key);
        redraw_invalidate_scene(window);
    });
    Panes::new(core).destroy_pane(key);
}

pub(crate) fn window_destroy_panes(core: &CoreState, key: WindowKey) {
    core.with_registry_mut(|registry| {
        registry
            .window_mut(key)
            .expect("window disappeared")
            .last_panes
            .clear();
    });
    // Destroy in index order, retaining the remaining membership across re-entrant teardown.
    let panes = core.with_registry(|registry| {
        let window = registry
            .window(key)
            .expect("window disappeared");
        window
            .pane_keys()
            .collect::<Vec<_>>()
    });
    for pane_key in panes {
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("window disappeared");
            window
                .panes
                .retain(|&candidate| candidate != pane_key);
            window
                .z_order
                .retain(|&candidate| candidate != pane_key);
        });
        Panes::new(core).destroy_pane(pane_key);
    }
}

pub fn window_pane_find_by_id(core: &CoreState, id: PaneId) -> *mut Pane {
    core.with_registry_mut(|registry| {
        let Some(key) = registry.pane_key_by_id(id) else {
            return ptr::null_mut();
        };
        registry
            .pane_mut(key)
            .map_or(ptr::null_mut(), ptr::from_mut)
    })
}

pub(crate) fn window_pane_wait_finish(core: &CoreState, key: PaneKey) {
    let completion = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(key)
            .expect("waiting pane disappeared");
        let item_id = pane
            .wait_item
            .take()?;
        let signal = pane.status & 0x7f;
        let retval = if !pane
            .flags
            .contains(PaneFlags::STATUSREADY)
        {
            0
        } else if signal == 0 {
            (pane.status & 0xff00) >> 8
        } else if signal < 127 {
            signal + 128
        } else {
            0
        };
        Some((item_id, retval))
    });
    let Some((item_id, retval)) = completion else { return };
    if !core
        .command_queues()
        .item(item_id)
        .is_current()
    {
        return;
    }
    let client_key = core
        .command_queues()
        .item(item_id)
        .client_key();
    if let Some(client_key) = client_key {
        core.with_registry_mut(|registry| {
            let session = registry
                .client(client_key)
                .expect("waiting client disappeared")
                .session_key();
            if session.is_none_or(|key| {
                registry
                    .session(key)
                    .is_none()
            }) {
                registry
                    .client_mut(client_key)
                    .expect("waiting client disappeared")
                    .retval = retval;
            }
        });
    }
    core.command_queues()
        .continue_item(item_id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::model::ModelRegistry;
    use crate::platform::osdep_linux::has_pending_data as pane_descriptor_has_data;

    mod descriptor_data {
        use super::*;
        use std::io::{Read, Write};
        use std::os::fd::AsFd;

        /// Given a live stream, when bytes arrive and are drained, then only unread bytes count as data.
        #[test]
        fn unread_bytes_gate_destruction_but_eof_does_not() {
            // Given
            let (mut reader, mut writer) = std::os::unix::net::UnixStream::pair().unwrap();
            assert!(!pane_descriptor_has_data(reader.as_fd()));
            // When / Then
            writer
                .write_all(b"\0\xffpayload")
                .unwrap();
            assert!(pane_descriptor_has_data(reader.as_fd()));
            let mut bytes = [0; 9];
            reader
                .read_exact(&mut bytes)
                .unwrap();
            assert_eq!(&bytes, b"\0\xffpayload");
            assert!(!pane_descriptor_has_data(reader.as_fd()));
            drop(writer);
            assert!(!pane_descriptor_has_data(reader.as_fd()), "EOF has no buffered bytes");
        }

        /// Given a regular file, when FIONREAD fails, then the caller treats it as having no pending data.
        #[test]
        fn unsupported_descriptors_have_no_pending_data() {
            // Given
            let file = std::fs::File::open("/dev/null").unwrap();
            // When / Then
            assert!(!pane_descriptor_has_data(file.as_fd()));
        }
    }

    #[test]
    fn pane_registration_and_pins_gate_reclaim() {
        let mut registry = ModelRegistry::new();
        let key = PaneRecordsMut::new(&mut registry).create_pane(Box::new(Pane::empty()));
        assert_eq!(registry.pane_key_by_id(PaneId::new(0)), Some(key));
        assert_eq!(
            registry
                .pane(key)
                .unwrap()
                .model_key(),
            key
        );
        assert_eq!(registry.pin_pane(key), Ok(2));
        assert!(
            registry
                .remove_pane(key)
                .is_none()
        );
        assert_eq!(registry.unpin_pane(key), Ok(1));
        assert!(
            registry
                .remove_pane(key)
                .is_none()
        );
        assert_eq!(registry.unpin_pane(key), Ok(0));
        assert!(
            registry
                .remove_pane(key)
                .is_some()
        );
    }

    #[test]
    fn losing_modal_pane_restores_history_and_commits_changed_flag() {
        let mut registry = ModelRegistry::new();
        let window_key = registry
            .window_registry_mut()
            .create_window(Box::new(window_empty()));
        let previous = PaneRecordsMut::new(&mut registry).create_pane(Box::new(Pane::empty()));
        let modal = PaneRecordsMut::new(&mut registry).create_pane(Box::new(Pane::empty()));
        PaneRecordsMut::new(&mut registry).insert_pane_order(window_key, previous, None, 0);
        PaneRecordsMut::new(&mut registry).insert_pane_order(window_key, modal, Some(previous), SPAWN_FLOATING);
        let window = registry
            .window_mut(window_key)
            .unwrap();
        window.active = Some(modal);
        window.modal = Some(modal);
        window.modal_last = Some(previous);
        window
            .last_panes
            .extend([modal, previous]);
        window.was_zoomed = Some(modal);
        assert_eq!(
            PaneRecordsMut::new(&mut registry).lose_pane(window_key, modal, Some(previous), None),
            Some(previous)
        );
        let window = registry
            .window(window_key)
            .unwrap();
        assert_eq!(window.active_key(), Some(previous));
        assert_eq!(window.modal_key(), None);
        assert_eq!(window.modal_last, None);
        assert_eq!(window.was_zoomed_key(), None);
        assert!(
            window
                .last_panes
                .is_empty()
        );
        assert!(
            registry
                .pane(previous)
                .unwrap()
                .flags
                .contains(PaneFlags::CHANGED)
        );
    }

    #[test]
    fn pending_pane_keeps_destroyed_window_storage_but_not_identity() {
        crate::mux::window::tests::pending_pane_keeps_destroyed_window_storage_but_not_identity();
    }
}

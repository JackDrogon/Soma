use super::*;

pub(crate) fn window_empty() -> Window {
    // layout-shim
    Window::empty()
}

pub fn window_find_by_id(core: &CoreState, id: WindowId) -> *mut Window {
    core.with_registry_mut(|registry| {
        let Some(key) = registry.window_key_by_id(id) else {
            return ptr::null_mut();
        };
        registry
            .window_mut(key)
            .map_or(ptr::null_mut(), ptr::from_mut)
    })
}

pub(crate) fn window_update_activity(core: &CoreState, key: WindowKey) {
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(key)
            .expect("activity window disappeared");
        window.activity_time = crate::mux::session::SessionTime::now().into();
    });
    crate::mux::alerts::Alerts::new(core).queue(key, crate::mux::alerts::AlertFlags::ACTIVITY);
}

pub(crate) fn window_add_ref(core: &CoreState, key: WindowKey, source: &[u8]) {
    Windows::new(core).retain_window(key, source);
}

pub(crate) fn window_remove_ref(core: &CoreState, key: WindowKey, source: &[u8]) {
    core.release_window(key, source);
}

pub(crate) fn window_set_name(core: &CoreState, key: WindowKey, new_name: &[u8], untrusted: bool) {
    let Some(name) = clean_name(crate::platform::bytes::c_string_bytes(new_name), untrusted) else {
        return;
    };
    let previous_name = core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(key)
            .expect("renamed window disappeared");
        mem::replace(&mut window.name, name)
    });
    let mut target = FindState::default();
    target.fill_from_window(core, key, FindFlags::empty());
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, &target);
    payload.set_window_key(core, b"window", key);
    payload.set(b"old_name", &previous_name);
    core.with_registry(|registry| {
        let window = registry
            .window(key)
            .expect("renamed window disappeared");
        payload.set(b"new_name", &window.name);
    });
    core.events()
        .fire(Notification::WindowRenamed(payload));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::model::{ModelRegistry, WindowRemoveError};

    mod link_retention {
        use super::*;

        /// Given two links and a pin, when links are released, then the window stays until the pin is gone.
        #[test]
        fn unlinking_does_not_remove_pinned_storage() {
            // Given
            let mut registry = ModelRegistry::new();
            let key = registry
                .window_registry_mut()
                .create_window(Box::new(window_empty()));
            registry
                .retain_window_link(key)
                .unwrap();
            registry
                .retain_window_link(key)
                .unwrap();
            registry
                .pin_window(key)
                .unwrap();

            // When
            registry
                .release_window_link(key)
                .unwrap();
            registry
                .release_window_link(key)
                .unwrap();

            // Then
            assert_eq!(
                registry
                    .window_registry()
                    .window_references(key),
                1,
                "the pin still owns {key:?}"
            );
            assert!(
                registry
                    .window(key)
                    .is_some(),
                "unlink does not destroy {key:?}"
            );
            registry
                .unpin_window(key)
                .unwrap();
            assert_eq!(
                registry
                    .window_registry()
                    .window_references(key),
                0,
                "all owners released {key:?}"
            );
            assert!(
                registry
                    .window(key)
                    .is_some(),
                "explicit destruction is still required"
            );
        }
    }

    #[test]
    fn registered_window_has_identity_and_counts_links_and_pins() {
        let mut registry = ModelRegistry::new();
        let key = registry
            .window_registry_mut()
            .create_window(Box::new(window_empty()));
        assert_eq!(registry.window_key_by_id(WindowId::new(0)), Some(key));
        assert_eq!(
            registry
                .window(key)
                .unwrap()
                .key,
            Some(key)
        );
        registry
            .retain_window_link(key)
            .unwrap();
        registry
            .pin_window(key)
            .unwrap();
        assert_eq!(
            registry
                .window_registry()
                .window_references(key),
            2
        );
        registry
            .window_mut(key)
            .unwrap()
            .destroyed = true;
        assert!(matches!(registry.take_destroyed_window_if_orphaned(key), Err(WindowRemoveError::InUse(_))));
        registry
            .release_window_link(key)
            .unwrap();
        assert!(matches!(registry.take_destroyed_window_if_orphaned(key), Err(WindowRemoveError::InUse(_))));
        registry
            .unpin_window(key)
            .unwrap();
        assert!(
            registry
                .take_destroyed_window_if_orphaned(key)
                .unwrap()
                .is_some()
        );
    }
}

use std::ffi::c_void;
use std::num::NonZeroU64;
use std::ptr::NonNull;

use crate::app::server_client::client;
use crate::runtime::slots::{GenerationalKey, GenerationalSlots};

use super::session::session;
use super::window::{window, window_pane};

macro_rules! model_key {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        #[repr(transparent)]
        pub(crate) struct $name(NonZeroU64);

        impl GenerationalKey for $name {
            fn from_parts(slot: u32, generation: u32) -> Option<Self> {
                if slot == 0 || generation == 0 {
                    return None;
                }
                Some(Self(NonZeroU64::new(
                    (u64::from(generation) << 32) | u64::from(slot),
                )?))
            }

            fn slot(self) -> u32 {
                self.0.get() as u32
            }

            fn generation(self) -> u32 {
                (self.0.get() >> 32) as u32
            }
        }
    };
}

model_key!(SessionKey);
model_key!(WindowKey);
model_key!(PaneKey);
model_key!(ClientKey);

struct Owners<K, T> {
    entries: GenerationalSlots<K, Box<T>>,
}

impl<K, T> Default for Owners<K, T> {
    fn default() -> Self {
        Self {
            entries: GenerationalSlots::default(),
        }
    }
}

impl<K: GenerationalKey, T> Owners<K, T> {
    fn try_insert(&mut self, value: Box<T>) -> Result<K, Box<T>> {
        self.entries.try_insert(value)
    }

    fn get(&self, key: K) -> Option<&T> {
        self.entries.get(key).map(Box::as_ref)
    }

    fn get_mut(&mut self, key: K) -> Option<&mut T> {
        self.entries.get_mut(key).map(Box::as_mut)
    }

    fn remove(&mut self, key: K) -> Option<Box<T>> {
        self.entries.remove(key)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct WindowUsage {
    pub(crate) links: usize,
    pub(crate) pins: usize,
}

struct WindowEntry<T> {
    value: Box<T>,
    usage: WindowUsage,
}

struct WindowOwners<K, T> {
    entries: GenerationalSlots<K, WindowEntry<T>>,
}

impl<K, T> Default for WindowOwners<K, T> {
    fn default() -> Self {
        Self {
            entries: GenerationalSlots::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WindowUseError {
    Missing,
    LinkOverflow,
    PinOverflow,
    NoLink,
    NoPin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WindowRemoveError {
    Missing,
    InUse(WindowUsage),
}

impl<K: GenerationalKey, T> WindowOwners<K, T> {
    fn try_insert(&mut self, value: Box<T>) -> Result<K, Box<T>> {
        self.entries
            .try_insert(WindowEntry {
                value,
                usage: WindowUsage::default(),
            })
            .map_err(|entry| entry.value)
    }

    fn get(&self, key: K) -> Option<&T> {
        self.entries.get(key).map(|entry| entry.value.as_ref())
    }

    fn get_mut(&mut self, key: K) -> Option<&mut T> {
        self.entries.get_mut(key).map(|entry| entry.value.as_mut())
    }

    fn retain_link(&mut self, key: K) -> Result<usize, WindowUseError> {
        let entry = self.entries.get_mut(key).ok_or(WindowUseError::Missing)?;
        entry.usage.links = entry
            .usage
            .links
            .checked_add(1)
            .ok_or(WindowUseError::LinkOverflow)?;
        Ok(entry.usage.links)
    }

    fn release_link(&mut self, key: K) -> Result<usize, WindowUseError> {
        let entry = self.entries.get_mut(key).ok_or(WindowUseError::Missing)?;
        entry.usage.links = entry
            .usage
            .links
            .checked_sub(1)
            .ok_or(WindowUseError::NoLink)?;
        Ok(entry.usage.links)
    }

    fn pin(&mut self, key: K) -> Result<usize, WindowUseError> {
        let entry = self.entries.get_mut(key).ok_or(WindowUseError::Missing)?;
        entry.usage.pins = entry
            .usage
            .pins
            .checked_add(1)
            .ok_or(WindowUseError::PinOverflow)?;
        Ok(entry.usage.pins)
    }

    fn unpin(&mut self, key: K) -> Result<usize, WindowUseError> {
        let entry = self.entries.get_mut(key).ok_or(WindowUseError::Missing)?;
        entry.usage.pins = entry
            .usage
            .pins
            .checked_sub(1)
            .ok_or(WindowUseError::NoPin)?;
        Ok(entry.usage.pins)
    }

    fn usage(&self, key: K) -> Option<WindowUsage> {
        self.entries.get(key).map(|entry| entry.usage)
    }

    fn remove(&mut self, key: K) -> Result<Box<T>, WindowRemoveError> {
        let usage = self.usage(key).ok_or(WindowRemoveError::Missing)?;
        if usage != WindowUsage::default() {
            return Err(WindowRemoveError::InUse(usage));
        }
        Ok(self
            .entries
            .remove(key)
            .expect("checked window entry disappeared")
            .value)
    }
}

#[derive(Default)]
pub(crate) struct ModelRegistry {
    sessions: Owners<SessionKey, session>,
    windows: WindowOwners<WindowKey, window>,
    panes: Owners<PaneKey, window_pane>,
    clients: GenerationalSlots<ClientKey, NonNull<client>>,
}

/// Non-owning access to the driver-owned model registry.
///
/// `RoleDriver` keeps the registry in one stable `Box` allocation. This handle
/// is valid only while that driver is alive and must not be used to carry a
/// registry borrow across a callback boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(transparent)]
pub(crate) struct ModelHandle(NonNull<c_void>);

impl ModelHandle {
    /// Runs one short, exclusive registry operation.
    ///
    /// # Safety
    ///
    /// The originating `RoleDriver` must still own the registry, and no other
    /// model access may overlap or re-enter this closure. References derived
    /// from `registry` must not be retained after the closure returns.
    pub(crate) unsafe fn with_registry<R>(
        mut self,
        use_registry: impl FnOnce(&mut ModelRegistry) -> R,
    ) -> R {
        use_registry(unsafe { self.0.cast::<ModelRegistry>().as_mut() })
    }
}

impl ModelRegistry {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn handle(&mut self) -> ModelHandle {
        ModelHandle(NonNull::from(self).cast())
    }

    pub(crate) fn try_insert_session(
        &mut self,
        value: Box<session>,
    ) -> Result<SessionKey, Box<session>> {
        self.sessions.try_insert(value)
    }

    pub(crate) fn session(&self, key: SessionKey) -> Option<&session> {
        self.sessions.get(key)
    }

    pub(crate) fn session_mut(&mut self, key: SessionKey) -> Option<&mut session> {
        self.sessions.get_mut(key)
    }

    pub(crate) fn remove_session(&mut self, key: SessionKey) -> Option<Box<session>> {
        self.sessions.remove(key)
    }

    pub(crate) fn try_insert_window(
        &mut self,
        value: Box<window>,
    ) -> Result<WindowKey, Box<window>> {
        self.windows.try_insert(value)
    }

    pub(crate) fn window(&self, key: WindowKey) -> Option<&window> {
        self.windows.get(key)
    }

    pub(crate) fn window_mut(&mut self, key: WindowKey) -> Option<&mut window> {
        self.windows.get_mut(key)
    }

    pub(crate) fn retain_window_link(&mut self, key: WindowKey) -> Result<usize, WindowUseError> {
        self.windows.retain_link(key)
    }

    pub(crate) fn release_window_link(&mut self, key: WindowKey) -> Result<usize, WindowUseError> {
        self.windows.release_link(key)
    }

    pub(crate) fn pin_window(&mut self, key: WindowKey) -> Result<usize, WindowUseError> {
        self.windows.pin(key)
    }

    pub(crate) fn unpin_window(&mut self, key: WindowKey) -> Result<usize, WindowUseError> {
        self.windows.unpin(key)
    }

    pub(crate) fn window_usage(&self, key: WindowKey) -> Option<WindowUsage> {
        self.windows.usage(key)
    }

    pub(crate) fn remove_window(
        &mut self,
        key: WindowKey,
    ) -> Result<Box<window>, WindowRemoveError> {
        self.windows.remove(key)
    }

    pub(crate) fn try_insert_pane(
        &mut self,
        value: Box<window_pane>,
    ) -> Result<PaneKey, Box<window_pane>> {
        self.panes.try_insert(value)
    }

    pub(crate) fn pane(&self, key: PaneKey) -> Option<&window_pane> {
        self.panes.get(key)
    }

    pub(crate) fn pane_mut(&mut self, key: PaneKey) -> Option<&mut window_pane> {
        self.panes.get_mut(key)
    }

    pub(crate) fn remove_pane(&mut self, key: PaneKey) -> Option<Box<window_pane>> {
        self.panes.remove(key)
    }

    /// Snapshot stable owner addresses; callers must revalidate keys after callbacks.
    pub(crate) fn pane_pointers(&mut self) -> Vec<*mut window_pane> {
        self.panes
            .entries
            .values_mut()
            .map(|pane| &mut **pane as *mut window_pane)
            .collect()
    }

    /// The caller keeps the `Box<client>` alive and at a stable address until
    /// the returned key has been unregistered.
    pub(crate) unsafe fn try_register_client(
        &mut self,
        value: NonNull<client>,
    ) -> Result<ClientKey, NonNull<client>> {
        self.clients.try_insert(value)
    }

    pub(crate) fn client(&self, key: ClientKey) -> Option<NonNull<client>> {
        self.clients.get(key).copied()
    }

    pub(crate) fn client_pointers(&self) -> Vec<*mut client> {
        self.clients
            .values()
            .map(|client| client.as_ptr())
            .collect()
    }

    pub(crate) fn unregister_client(&mut self, key: ClientKey) -> Option<NonNull<client>> {
        self.clients.remove(key)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::mem::{needs_drop, size_of};
    use std::rc::Rc;

    use super::*;

    model_key!(FixtureKey);

    #[derive(Debug)]
    struct Fixture {
        drops: Rc<Cell<usize>>,
    }

    unsafe extern "C" fn accept_nullable_model_keys(
        _session: Option<SessionKey>,
        _window: Option<WindowKey>,
        _pane: Option<PaneKey>,
        _client: Option<ClientKey>,
    ) {
    }

    #[test]
    fn model_keys_have_ffi_safe_nullable_word_representation() {
        assert_eq!(size_of::<SessionKey>(), size_of::<u64>());
        assert_eq!(size_of::<Option<SessionKey>>(), size_of::<u64>());
        let _ffi_shape = accept_nullable_model_keys;
    }

    #[test]
    fn model_handle_is_non_owning_and_stable_when_its_box_moves() {
        assert_eq!(size_of::<ModelHandle>(), size_of::<*mut c_void>());
        assert!(!needs_drop::<ModelHandle>());

        let mut owner = Box::new(ModelRegistry::new());
        let handle = owner.handle();
        let before = unsafe { handle.with_registry(|registry| registry as *mut ModelRegistry) };
        let mut moved_owner = owner;
        let after = unsafe { handle.with_registry(|registry| registry as *mut ModelRegistry) };

        assert_eq!(before, after);
        assert_eq!(handle, moved_owner.handle());
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.drops.set(self.drops.get() + 1);
        }
    }

    #[test]
    fn owner_slots_reuse_generation_and_keep_box_addresses_stable() {
        let drops = Rc::new(Cell::new(0));
        let mut owners = Owners::<FixtureKey, Fixture>::default();
        let first = owners
            .try_insert(Box::new(Fixture {
                drops: drops.clone(),
            }))
            .expect("first fixture insertion failed");
        let first_address = owners.get(first).unwrap() as *const Fixture;

        for _ in 0..128 {
            owners
                .try_insert(Box::new(Fixture {
                    drops: drops.clone(),
                }))
                .expect("fixture insertion failed");
        }
        assert_eq!(owners.get(first).unwrap() as *const Fixture, first_address);

        drop(owners.remove(first).expect("fixture removal failed"));
        let reused = owners
            .try_insert(Box::new(Fixture {
                drops: drops.clone(),
            }))
            .expect("fixture reinsertion failed");
        assert_eq!(reused.slot(), first.slot());
        assert_eq!(reused.generation(), first.generation() + 1);
        assert!(owners.get(first).is_none());
        assert!(owners.get(reused).is_some());

        drop(owners);
        assert_eq!(drops.get(), 130);
    }

    #[test]
    fn shared_links_and_pins_block_removal_until_released() {
        let drops = Rc::new(Cell::new(0));
        let mut windows = WindowOwners::<FixtureKey, Fixture>::default();
        let key = windows
            .try_insert(Box::new(Fixture {
                drops: drops.clone(),
            }))
            .expect("window fixture insertion failed");

        assert_eq!(windows.retain_link(key), Ok(1));
        assert_eq!(windows.retain_link(key), Ok(2));
        assert_eq!(windows.pin(key), Ok(1));
        assert_eq!(
            windows.remove(key).err(),
            Some(WindowRemoveError::InUse(WindowUsage { links: 2, pins: 1 }))
        );
        assert_eq!(drops.get(), 0);

        assert_eq!(windows.release_link(key), Ok(1));
        assert!(matches!(
            windows.remove(key),
            Err(WindowRemoveError::InUse(WindowUsage { links: 1, pins: 1 }))
        ));
        assert_eq!(windows.release_link(key), Ok(0));
        assert_eq!(windows.unpin(key), Ok(0));

        let value = windows.remove(key).expect("unused window was not removed");
        assert_eq!(drops.get(), 0);
        drop(value);
        assert_eq!(drops.get(), 1);
        assert_eq!(windows.remove(key).err(), Some(WindowRemoveError::Missing));
    }
}

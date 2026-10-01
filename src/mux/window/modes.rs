use super::*;

/// Mode dispatch over the root, with no registry borrow held across callbacks.
#[derive(Clone, Copy)]
pub(crate) struct Modes<'a> {
    core: &'a CoreState,
}

impl<'a> Modes<'a> {
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    pub(crate) fn with_mode<T>(&self, id: ModeId, callback: impl FnOnce(&mut ModeCtx<'_>) -> T) -> Option<T> {
        let found = self
            .core
            .with_registry_mut(|registry| {
                let Some(pane) = registry.pane_mut(id.pane) else {
                    return false;
                };
                let Some(entry) = pane
                    .mode_entries
                    .get_mut(&id)
                else {
                    return false;
                };
                entry.dispatch_depth += 1;
                true
            });
        if !found {
            return None;
        }
        let mut context = ModeCtx::new(self.core, id);
        let result = callback(&mut context);
        let release = self
            .core
            .with_registry_mut(|registry| {
                let Some(pane) = registry.pane_mut(id.pane) else {
                    return false;
                };
                let Some(entry) = pane
                    .mode_entries
                    .get_mut(&id)
                else {
                    return false;
                };
                entry.dispatch_depth -= 1;
                entry.removed && entry.dispatch_depth == 0
            });
        if release {
            drop(take_mode_entry(self.core, id));
        }
        Some(result)
    }
}

//! The events layer's fixture for this crate's tests and other crates' tests.

use crate::events::EventsBorrow;
use crate::events::event_dispatch_state::EventDispatchState;
use crate::events::event_monitor_state::EventMonitorState;
use crate::events::hooks::HookMonitorRegistry;
use crate::events::monitor::{MonitorBorrow, MonitorSet};
use crate::format::test_support::FormatFixture;
use crate::format::{FormatBorrow, PanePresentationAccess};
use crate::kernel::model_key::MonitorKey;
use crate::kernel::slots::SlotMap;

/// The format fixture's stores plus the three stores the events bundle lends: monitor sets, the sink registry and hook
/// monitor registrations. Dispatch runs in the server (`event_dispatch::fire`); events owns only the cursor, so this
/// fixture does not fire.
pub struct EventsFixture {
    formats: FormatFixture,
    monitors: EventMonitorState,
    dispatch: EventDispatchState,
    hook_monitors: HookMonitorRegistry,
}

impl EventsFixture {
    /// Fresh stores without option defaults or hook events, as an empty role root starts them.
    pub fn new() -> Self {
        Self {
            formats: FormatFixture::new(),
            monitors: EventMonitorState::new(),
            dispatch: EventDispatchState::new(),
            hook_monitors: HookMonitorRegistry::default(),
        }
    }

    /// The events bundle over this fixture's stores, assembled as the role root assembles it.
    pub fn borrow(&self) -> EventsBorrow<'_> {
        self.over(
            self.formats
                .borrow(),
        )
    }

    /// The events bundle whose format queries see `presentation`, for a layer above that owns pane modes.
    pub fn borrow_presenting<'a>(&'a self, presentation: &'a dyn PanePresentationAccess) -> EventsBorrow<'a> {
        self.over(
            self.formats
                .borrow_presenting(presentation),
        )
    }

    /// The one assembly of the events bundle over a format bundle.
    fn over<'a>(&'a self, formats: FormatBorrow<'a>) -> EventsBorrow<'a> {
        EventsBorrow::new(MonitorBorrow::new(formats, &self.monitors), &self.dispatch, &self.hook_monitors)
    }

    /// The format fixture below, for its client, session, mux and tree steps.
    pub fn formats(&self) -> &FormatFixture {
        &self.formats
    }

    /// Runs one short exclusive borrow of the monitor sets; it must end before a monitor callback runs.
    pub fn with_monitors_mut<R>(&self, update: impl FnOnce(&mut SlotMap<MonitorKey, MonitorSet>) -> R) -> R {
        update(
            &mut self
                .monitors
                .registry()
                .borrow_mut(),
        )
    }
}

/// The monitor-set store's crate-private cell.
pub mod event_monitor_state {
    pub use crate::events::test_hooks::registry;
}

/// Reads of the sink registry's private dispatch state.
pub mod event_registry {
    pub use crate::events::test_hooks::{dispatch_depth, is_dead, named_sink_count, sink_count};
}

/// Named forwarders to a monitor's module-private borrow, subscription history, session registration and previous
/// value.
pub mod monitor {
    pub use crate::events::test_hooks::{for_session, last, window_history, with};
}

/// Named forwarders to a payload's crate-private markers and target reconstruction.
pub mod notification_data {
    pub use crate::events::test_hooks::{get_target, queue_item, set_hook_monitor};
}

/// Named forwarders to the module-private hook parser and insertion steps.
pub mod hooks {
    pub use crate::events::test_hooks::{compile, insert, insert_event};
}

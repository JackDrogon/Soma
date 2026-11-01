use std::cell::{Cell, RefCell};
use std::rc::Rc;

use bstr::BString;
use jiff::Timestamp;
use soma_buffer::paste_store::BufferState;
use soma_client::client_borrow::ClientBorrow;
use soma_client::client_registry::ClientRegistry;
use soma_config::config_globals::ConfigGlobals;
use soma_config::config_state::ConfigState;
use soma_config::options::option_owner::OptionOwner;
use soma_deadline::deadline_state::DeadlineState;
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::pane_screens::PaneScreens;
use soma_emulator::screen::screen::Screen;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_kernel::model_key::PaneKey;
use soma_kernel::pane_mode_facts::PaneModeFacts;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::mux_borrow::MuxBorrow;
use soma_mux::options::option_view::OptionView;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_process::pane::pane_process_registry::{PaneProcessRecord, PaneProcessRegistry};
use soma_process::process_state::ProcessState;
use soma_queue::queue_store::QueueStore;
use soma_runtime::pending_work::PendingWork;
use soma_slots::companion_slots::CompanionSlots;
use soma_text::width::width_table::WidthTable;
use soma_time::time_locale::TimeLocale;

use super::format_start_state::FormatStartState;
use super::jobs::format_job_registry::FormatJobRegistry;
use super::jobs::format_job_store::FormatJobStore;
use super::pane_presentation_access::{PaneModeSummary, PaneModeValue, PanePresentationAccess};

/// Concrete live state and narrow callback effects borrowed for one format evaluation.
/// Copying this bundle neither borrows cells nor snapshots values or retains owners.
#[derive(Clone, Copy)]
pub struct FormatBorrow<'a> {
    clients: ClientBorrow<'a>,
    jobs: &'a FormatJobStore,
    starts: &'a FormatStartState,
    buffers: &'a BufferState,
    time_locale: &'a TimeLocale,
    start_time: &'a Cell<Timestamp>,
    socket_path: &'a RefCell<BString>,
    style_links: &'a StyleHyperlinkStore,
    presentation: &'a dyn PanePresentationAccess,
}

/// Composition-root inputs for one live formatter bundle.
#[derive(Clone, Copy)]
pub struct FormatBorrowInit<'a> {
    /// Live client state and lower-context inputs used by target and builtin lookups.
    pub clients: ClientBorrow<'a>,
    /// Role-owned cache retaining shell-job results across format evaluations.
    pub jobs: &'a FormatJobStore,
    /// Deferred job-start queue consumed by the role driver after expansion.
    pub starts: &'a FormatStartState,
    /// Paste-buffer storage used by buffer defaults and builtin callbacks.
    pub buffers: &'a BufferState,
    /// Startup-selected locale used for calendar names and time formatting.
    pub time_locale: &'a TimeLocale,
    /// Live server-start timestamp used by startup-time and relative-time formats.
    pub start_time: &'a Cell<Timestamp>,
    /// Live raw socket-path bytes exposed by server format callbacks.
    pub socket_path: &'a RefCell<BString>,
    /// Role-owned `link=` URI registry shared with styled format drawing.
    pub style_links: &'a StyleHyperlinkStore,
    /// Borrowed UI boundary for mode facts and visible-screen queries.
    pub presentation: &'a dyn PanePresentationAccess,
}

impl<'a> FormatBorrow<'a> {
    /// Assembles formatter inputs without borrowing stores or sampling policy.
    pub fn new(init: FormatBorrowInit<'a>) -> Self {
        Self {
            clients: init.clients,
            jobs: init.jobs,
            starts: init.starts,
            buffers: init.buffers,
            time_locale: init.time_locale,
            start_time: init.start_time,
            socket_path: init.socket_path,
            style_links: init.style_links,
            presentation: init.presentation,
        }
    }

    /// Projects live client inputs and their lower-context bundle.
    pub fn clients(self) -> ClientBorrow<'a> {
        self.clients
    }

    /// Returns the format job cache owners.
    pub fn jobs(self) -> &'a FormatJobStore {
        self.jobs
    }

    /// Returns the pending format-start state.
    pub fn starts(self) -> &'a FormatStartState {
        self.starts
    }

    /// Returns the paste buffer state.
    pub fn buffers(self) -> &'a BufferState {
        self.buffers
    }

    /// Returns the role's startup time locale.
    pub fn time_locale(self) -> &'a TimeLocale {
        self.time_locale
    }

    /// Returns the live server start timestamp.
    pub fn start_time(self) -> &'a Cell<Timestamp> {
        self.start_time
    }

    /// Returns the live socket path cell.
    pub fn socket_path(self) -> &'a RefCell<BString> {
        self.socket_path
    }

    /// Returns the style hyperlink store.
    pub fn style_links(self) -> &'a StyleHyperlinkStore {
        self.style_links
    }

    /// Returns the pane presentation query boundary.
    pub fn presentation(self) -> &'a dyn PanePresentationAccess {
        self.presentation
    }

    /// Projects model, process and screen inputs through the client bundle.
    pub fn mux(self) -> MuxBorrow<'a> {
        self.clients
            .mux()
    }

    /// Returns the pane screen store from the lower mux bundle.
    pub fn pane_screens(self) -> &'a PaneScreenStore {
        self.mux()
            .screens()
    }

    /// Returns live global configuration from the lower mux bundle.
    pub fn globals(self) -> &'a ConfigGlobals {
        self.mux()
            .globals()
    }

    /// Returns the process state from the lower mux bundle.
    pub fn process(self) -> &'a ProcessState {
        self.mux()
            .process()
    }

    /// Returns configuration from the client bundle.
    pub fn config(self) -> &'a ConfigState {
        self.clients
            .config()
    }

    /// Returns the shared width table from the lower mux bundle.
    pub fn widths(self) -> &'a Rc<WidthTable> {
        self.mux()
            .widths()
    }

    /// Returns the shared character diagnostics table from the client bundle.
    pub fn characters(self) -> &'a Rc<LoggedCharacterTable> {
        self.clients
            .characters()
    }

    /// Returns deadline state from the lower mux bundle.
    pub fn deadlines(self) -> &'a DeadlineState {
        self.mux()
            .deadlines()
    }

    /// Returns pending-work notification state from the lower mux bundle.
    pub fn pending(self) -> &'a PendingWork {
        self.mux()
            .pending_work()
    }

    /// Returns the shared queue store from the client bundle.
    pub fn queue_store(self) -> &'a QueueStore {
        self.clients
            .queue()
    }

    /// Checks model lifetime and samples UI mode facts within the same short model borrow.
    pub fn pane_mode_facts(self, pane: PaneKey) -> Option<PaneModeFacts> {
        self.with_registry(|models| {
            self.presentation
                .pane_mode_facts(models, pane)
        })
    }

    /// Checks model lifetime before reading the current UI stack summary.
    pub(crate) fn pane_mode_summary(self, pane: PaneKey) -> Option<PaneModeSummary> {
        self.with_registry(|models| {
            self.presentation
                .pane_mode_summary(models, pane)
        })
    }

    /// Supplies the live global-session word policy at the lazy query point, without presampling bytes.
    pub fn pane_mode_value(self, pane: PaneKey, value: PaneModeValue) -> Option<BString> {
        self.presentation
            .pane_mode_value(pane, value, self.options(OptionOwner::GlobalSession))
    }

    /// Reads a live base screen without mode selection; unregistered fixtures keep their empty defaults.
    /// The callback must not re-enter models or screens, run effects or retain screen references.
    pub(crate) fn with_base_screen<R>(self, key: PaneKey, read: impl FnOnce(&Screen) -> R) -> Option<R> {
        self.with_registry_and_screens(|models, screens| {
            models.pane(key)?;
            Some(match screens.get(key) {
                Some(screens) => read(screens.base()),
                None => read(&Screen::default()),
            })
        })
    }

    /// Acquires models before screen companions and releases screens first, before any external effects.
    ///
    /// # Panics
    /// Debug builds reject nested access to either store.
    pub(crate) fn with_registry_and_screens<R>(
        self,
        read: impl FnOnce(&ModelRegistry, &CompanionSlots<PaneKey, PaneScreens>) -> R,
    ) -> R {
        self.mux()
            .with_registry_and_screens(read)
    }

    /// A live option view for this owner, borrowing policy for the bundle's lifetime.
    pub fn options(self, owner: OptionOwner) -> OptionView<'a> {
        self.clients
            .options()
            .at(owner)
    }

    /// A shared query ends before any callback, effect or owner destruction.
    pub fn with_registry<R>(self, read: impl FnOnce(&ModelRegistry) -> R) -> R {
        self.mux()
            .with_registry(read)
    }

    /// Reads clients without retaining their borrow across callbacks or effects; must not re-enter clients.
    /// # Panics
    /// Panics on conflicting access, and in debug builds on any nested registry access.
    pub fn with_clients<R>(self, read: impl FnOnce(&ClientRegistry) -> R) -> R {
        self.clients
            .with_clients(read)
    }

    /// Mutates clients within one exclusive borrow; the closure must not re-enter the registry.
    /// # Panics
    /// Panics if the client registry is already borrowed.
    pub(crate) fn with_clients_mut<R>(self, update: impl FnOnce(&mut ClientRegistry) -> R) -> R {
        self.clients
            .with_clients_mut(update)
    }

    /// Acquires models before clients and releases clients first, as in other joint queries.
    pub fn with_registry_and_clients<R>(self, read: impl FnOnce(&ModelRegistry, &ClientRegistry) -> R) -> R {
        self.clients
            .with_registry_and_clients(read)
    }

    /// Reads a live pane companion, or skips the reader for a stale key; must not re-enter companions.
    /// # Panics
    /// Panics on conflicting access, and in debug builds on any nested companion access.
    pub(crate) fn with_pane_process<R>(
        self,
        pane: PaneKey,
        read: impl FnOnce(&PaneProcessRecord) -> R,
    ) -> Option<R> {
        self.mux()
            .with_pane_process(pane, read)
    }

    /// Acquires models before process companions and releases companions first.
    pub(crate) fn with_registry_and_pane_process<R>(
        self,
        read: impl FnOnce(&ModelRegistry, &PaneProcessRegistry) -> R,
    ) -> R {
        self.mux()
            .with_registry_and_pane_process(read)
    }

    /// Reads cache owners without retaining a borrow during expansion, queue admission or callbacks.
    /// # Panics
    /// Panics on conflicting access, and in debug builds on any nested cache access.
    pub(super) fn with_format_jobs<R>(self, read: impl FnOnce(&FormatJobRegistry) -> R) -> R {
        self.jobs
            .assert_registry_unborrowed();
        read(
            &self
                .jobs
                .registry()
                .borrow(),
        )
    }

    /// Updates cache state only; callbacks, queue admission and owner drops must follow this borrow.
    /// # Panics
    /// Panics if the cache registry is already borrowed.
    pub(super) fn with_format_jobs_mut<R>(self, update: impl FnOnce(&mut FormatJobRegistry) -> R) -> R {
        update(
            &mut self
                .jobs
                .registry()
                .borrow_mut(),
        )
    }
}

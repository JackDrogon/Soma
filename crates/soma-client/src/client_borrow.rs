use std::rc::Rc;
use std::time::Instant;

use soma_config::config_state::ConfigState;
use soma_config::key_bindings::key_bindings::KeyBindings;
use soma_config::options::option_owner::OptionOwner;
use soma_id::root_id::RootId;
use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::mux_borrow::MuxBorrow;
use soma_mux::options::option_views::OptionViews;
use soma_platform::account::HomeDirectory;
use soma_queue::queue_store::QueueStore;
use soma_runtime::pending_work::PendingWork;
use soma_runtime::turn_clock::TurnClock;
use soma_timer::timer_table::Timers;
use soma_tty::tty_state::TtyState;
use soma_tty::tty_timer::TtyTimers;

use super::client::ClientOutput;
use super::client_pins::ClientPins;
use super::client_registry::ClientRegistry;
use super::client_state::ClientState;
use super::client_timer::ClientTimers;
use super::file::client_file_owners::ClientFileOwners;
use super::queue_admission::QueueAdmission;

/// Live client data and lower-context segments, assembled only by the composition root.
#[derive(Clone, Copy)]
pub struct ClientBorrow<'a> {
    mux: MuxBorrow<'a>,
    clients: &'a ClientState,
    files: &'a ClientFileOwners,
    queue: &'a QueueStore,
    bindings: &'a KeyBindings,
    characters: &'a Rc<LoggedCharacterTable>,
    config: &'a ConfigState,
    tty: &'a TtyState,
    clock: &'a TurnClock,
    pending_work: &'a PendingWork,
    home: &'a HomeDirectory,
    root: RootId,
}

/// Composition-root inputs for the live client bundle.
#[derive(Clone, Copy)]
pub struct ClientBorrowInit<'a> {
    /// Model, process and screen stores shared with the client layer.
    pub mux: MuxBorrow<'a>,
    /// Live client records and their lifetime pins.
    pub clients: &'a ClientState,
    /// File transfers retained by this role.
    pub files: &'a ClientFileOwners,
    /// Command items accepted on behalf of clients.
    pub queue: &'a QueueStore,
    /// Key tables consulted when choosing client bindings.
    pub bindings: &'a KeyBindings,
    /// Shared character metadata used for text diagnostics.
    pub characters: &'a Rc<LoggedCharacterTable>,
    /// Configuration loading state shared by this role.
    pub config: &'a ConfigState,
    /// Terminal capability and output state for the role's clients.
    pub tty: &'a TtyState,
    /// Wall time sampled once for the current role turn.
    pub clock: &'a TurnClock,
    /// The role's wakeup and shutdown state for queued file, format and job work.
    pub pending_work: &'a PendingWork,
    /// Cached home directory used to resolve client paths.
    pub home: &'a HomeDirectory,
    /// Identity of the composition root that owns these stores.
    pub root: RootId,
}

impl<'a> ClientBorrow<'a> {
    /// Assembles live client inputs without borrowing stores or sampling policy.
    pub fn new(init: ClientBorrowInit<'a>) -> Self {
        Self {
            mux: init.mux,
            clients: init.clients,
            files: init.files,
            queue: init.queue,
            bindings: init.bindings,
            characters: init.characters,
            config: init.config,
            tty: init.tty,
            clock: init.clock,
            pending_work: init.pending_work,
            home: init.home,
            root: init.root,
        }
    }

    /// Projects the model, process and screen inputs.
    pub fn mux(self) -> MuxBorrow<'a> {
        self.mux
    }

    /// Returns the live client state.
    pub fn clients(self) -> &'a ClientState {
        self.clients
    }

    /// Returns the client file owners.
    pub fn files(self) -> &'a ClientFileOwners {
        self.files
    }

    /// Returns the shared command queue store.
    pub fn queue(self) -> &'a QueueStore {
        self.queue
    }

    /// Returns the live key bindings.
    pub fn bindings(self) -> &'a KeyBindings {
        self.bindings
    }

    /// Returns the shared character diagnostics table.
    pub fn characters(self) -> &'a Rc<LoggedCharacterTable> {
        self.characters
    }

    /// Returns the live configuration state.
    pub fn config(self) -> &'a ConfigState {
        self.config
    }

    /// Returns the terminal state.
    pub fn tty(self) -> &'a TtyState {
        self.tty
    }

    /// The clients' timers with the shared rank issuer and the turn's time.
    pub fn timers(self) -> ClientTimers<'a> {
        Timers::new(
            self.clients
                .timers(),
            self.mux
                .ranks(),
            self.turn_time(),
        )
    }

    /// The role's terminal timers with the shared rank issuer and the turn's time.
    pub fn tty_timers(self) -> TtyTimers<'a> {
        Timers::new(
            self.tty
                .timers(),
            self.mux
                .ranks(),
            self.turn_time(),
        )
    }

    /// The monotonic time sampled when the role woke for this turn.
    fn turn_time(self) -> Instant {
        self.mux
            .turn_time()
            .now()
    }

    /// Returns the role's per-turn wall clock sample.
    pub fn clock(self) -> &'a TurnClock {
        self.clock
    }

    /// Returns the role's wakeup and shutdown state for queued work.
    pub fn pending_work(self) -> &'a PendingWork {
        self.pending_work
    }

    /// Returns the cached home directory.
    pub fn home(self) -> &'a HomeDirectory {
        self.home
    }

    /// Returns the role root identity.
    pub fn root(self) -> RootId {
        self.root
    }

    /// Assembles pin issuance and deferred reclamation from the same live stores.
    pub fn pins(self) -> ClientPins<'a> {
        ClientPins::new(
            self.clients,
            self.mux
                .deferred_frees(),
        )
    }

    /// Assembles live model and global option views without sampling values.
    pub fn options(self) -> OptionViews<'a> {
        OptionViews::new(
            self.mux
                .mux(),
            self.mux
                .globals(),
        )
    }

    /// Runs one short shared client operation, preserving the nested-read check.
    pub fn with_clients<R>(self, read: impl FnOnce(&ClientRegistry) -> R) -> R {
        self.clients
            .assert_registry_unborrowed();
        let clients = self
            .clients
            .registry()
            .borrow();
        read(&clients)
    }

    /// Runs one exclusive client operation; effects must follow the borrow.
    pub fn with_clients_mut<R>(self, update: impl FnOnce(&mut ClientRegistry) -> R) -> R {
        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        update(&mut clients)
    }

    /// Projects the joint model/client rule without duplicating its acquisition order.
    pub fn with_registry_and_clients<R>(self, read: impl FnOnce(&ModelRegistry, &ClientRegistry) -> R) -> R {
        self.clients
            .with_registry_and_clients(
                self.mux
                    .mux(),
                read,
            )
    }

    /// Projects exclusive joint model/client access; callbacks follow release of both guards.
    pub fn with_registry_and_clients_mut<R>(
        self,
        update: impl FnOnce(&mut ModelRegistry, &mut ClientRegistry) -> R,
    ) -> R {
        self.clients
            .with_registry_and_clients_mut(
                self.mux
                    .mux(),
                update,
            )
    }

    /// Assembles terminal output from the same live segments without sampling their state.
    pub fn output(self) -> ClientOutput<'a> {
        ClientOutput::new(
            self.clients,
            self.tty,
            self.tty_timers(),
            self.options()
                .at(OptionOwner::Global),
        )
    }

    /// Assembles queue admission without retaining a root or a store guard.
    pub fn admission(self) -> QueueAdmission<'a> {
        QueueAdmission::new(self.clients, self.queue)
    }
}

use std::rc::Rc;

use super::client_state::ClientState;
use super::file::client_file_owners::ClientFileOwners;
use super::queue_admission::QueueAdmission;
use super::{ClientOutput, ClientPins, ClientRegistry};
use crate::config::ConfigState;
use crate::config::key_bindings::KeyBindings;
use crate::config::options::OptionOwner;
use crate::kernel::RootId;
use crate::mux::options::OptionViews;
use crate::mux::{ModelRegistry, MuxBorrow};
use crate::platform::account::HomeDirectory;
use crate::platform::text_diagnostics::LoggedCharacterTable;
use crate::queue::QueueStore;
use crate::runtime::TurnClock;
use crate::tty::tty_state::TtyState;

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
    home: &'a HomeDirectory,
    root: RootId,
}

/// Composition-root inputs for the live client bundle.
#[derive(Clone, Copy)]
pub struct ClientBorrowInit<'a> {
    pub mux: MuxBorrow<'a>,
    pub clients: &'a ClientState,
    pub files: &'a ClientFileOwners,
    pub queue: &'a QueueStore,
    pub bindings: &'a KeyBindings,
    pub characters: &'a Rc<LoggedCharacterTable>,
    pub config: &'a ConfigState,
    pub tty: &'a TtyState,
    pub clock: &'a TurnClock,
    pub home: &'a HomeDirectory,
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

    /// Returns the role's per-turn clock sample.
    pub fn clock(self) -> &'a TurnClock {
        self.clock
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
            self.mux
                .pending_work(),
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
            self.mux
                .deadlines(),
            self.options()
                .at(OptionOwner::Global),
        )
    }

    /// Assembles queue admission without retaining a root or a store guard.
    pub fn admission(self) -> QueueAdmission<'a> {
        QueueAdmission::new(self.clients, self.queue)
    }
}

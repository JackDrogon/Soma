use std::cell::{Cell, RefCell};

use soma_kernel::environment::environment::Environment;
use soma_kernel::model_key::ClientKey;

use crate::options::option_store::OptionStore;

/// Role-owned startup client identity, global option trees and environment.
/// Each tree and the environment retain an independent borrow boundary.
pub struct ConfigGlobals {
    cfg_client: Cell<Option<ClientKey>>,
    // Preserve global -> session -> window -> environment destruction order.
    global_options: RefCell<Box<OptionStore>>,
    global_session_options: RefCell<Box<OptionStore>>,
    global_window_options: RefCell<Box<OptionStore>>,
    global_environment: RefCell<Environment>,
}

impl ConfigGlobals {
    /// Starts without a startup client, with three empty global trees and no environment snapshot.
    pub fn new() -> Self {
        Self {
            cfg_client: Cell::new(None),
            global_options: RefCell::new(Box::new(OptionStore::new_global())),
            global_session_options: RefCell::new(Box::new(OptionStore::new_global())),
            global_window_options: RefCell::new(Box::new(OptionStore::new_global())),
            global_environment: RefCell::new(Environment::default()),
        }
    }

    /// Startup client's non-owning identity, or `None` once absent or disconnected.
    pub fn cfg_client(&self) -> Option<ClientKey> {
        self.cfg_client
            .get()
    }

    /// Replaces the startup identity without retaining client storage or resuming its queue.
    pub fn set_cfg_client(&self, client: Option<ClientKey>) {
        self.cfg_client
            .set(client);
    }

    /// Role-lifetime server option tree; callers choose a short, independently checked borrow.
    pub fn global_options(&self) -> &RefCell<Box<OptionStore>> {
        &self.global_options
    }

    /// Global defaults inherited by session option trees, with an independent borrow boundary.
    pub fn global_session_options(&self) -> &RefCell<Box<OptionStore>> {
        &self.global_session_options
    }

    /// Global defaults inherited by window option trees, with an independent borrow boundary.
    pub fn global_window_options(&self) -> &RefCell<Box<OptionStore>> {
        &self.global_window_options
    }

    /// Role-owned environment used for new sessions; borrowing does not copy its variables.
    pub fn global_environment(&self) -> &RefCell<Environment> {
        &self.global_environment
    }
}

impl Default for ConfigGlobals {
    fn default() -> Self {
        Self::new()
    }
}

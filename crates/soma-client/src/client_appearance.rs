use soma_kernel::colour::colour::{Colour, ThemeColour};
use soma_kernel::model_key::ClientKey;
use soma_kernel::theme::ClientTheme;

use super::client_state::ClientState;

/// Pure theme state steps; no client borrow survives a call.
pub struct ClientAppearance<'a> {
    clients: &'a ClientState,
    key: ClientKey,
}

impl<'a> ClientAppearance<'a> {
    /// Binds pure appearance steps to the client store without retaining a registry borrow.
    pub fn new(clients: &'a ClientState, key: ClientKey) -> Self {
        Self {
            clients,
            key,
        }
    }

    /// Commits the reported theme before publication and returns the previous value.
    pub fn commit_theme(&self, theme: ClientTheme) -> ClientTheme {
        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        let client = clients
            .client_mut(self.key)
            .expect("theme client disappeared");
        let previous = client.theme();
        client.set_theme(theme);
        previous
    }

    /// Rechecks state after notification callbacks, distinguishing removal from an unchanged theme.
    pub fn theme_changed(&self, previous: ClientTheme) -> Option<bool> {
        self.clients
            .assert_registry_unborrowed();
        let clients = self
            .clients
            .registry()
            .borrow();
        let client = clients.client(self.key)?;
        Some(client.theme() != previous)
    }

    /// Replaces the complete palette with its terminal slots under one exclusive client borrow.
    pub fn use_terminal_colours(&self) {
        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        let client = clients
            .client_mut(self.key)
            .expect("client is registered");
        for colour in ThemeColour::ALL {
            client.set_theme_colour(colour, Colour::Basic(colour.terminal_colour()));
        }
    }
}

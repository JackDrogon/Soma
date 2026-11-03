//! Async command keep-alives hand releases to the role instead of re-entering it during destruction.

use soma_id::model_key::{ClientKey, ClientPin, SessionKey};
use soma_mux::session::sessions::Sessions;
use soma_turn::release_queue::ReleaseSender;

use crate::command_borrow::CommandBorrow;

/// A retained owner to release at the role's next safe boundary.
pub enum CommandRelease {
    /// One client reference retained by a command future.
    Client(ClientPin),
    /// A session reference and the reason used when retaining it.
    Session(SessionKey, &'static [u8]),
}

/// Keeps captured command targets alive without holding a root or store borrow across waits.
#[must_use = "keep the pins alive for the command's asynchronous work"]
pub struct CommandPins {
    client: Option<ClientPin>,
    session: Option<SessionKey>,
    reason: &'static [u8],
    releases: ReleaseSender<CommandRelease>,
}

impl CommandPins {
    /// Adopts an already-retained client, such as a prepared command's parser provenance pin.
    pub fn from_client_pin(command: CommandBorrow<'_>, client: ClientPin) -> Self {
        Self {
            client: Some(client),
            session: None,
            reason: b"prepared command",
            releases: command
                .command_state()
                .release_sender(),
        }
    }

    /// Retains the resolved live targets now; destruction submits release facts without touching role state.
    pub fn retain(
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        reason: &'static [u8],
    ) -> Self {
        let client = client.map(|client| {
            command
                .clients()
                .with_clients_mut(|clients| clients.retain(client))
                .unwrap_or_else(|_| soma_log::fatalx!("failed to pin client"))
        });
        if let Some(session) = session {
            Sessions::new(command.mux()).pin(session, reason);
        }
        Self {
            client,
            session,
            reason,
            releases: command
                .command_state()
                .release_sender(),
        }
    }

    /// Copies the captured client identity without duplicating its keep-alive pin.
    pub fn client(&self) -> Option<ClientKey> {
        self.client
            .as_ref()
            .map(ClientPin::client)
    }
}

impl Drop for CommandPins {
    fn drop(&mut self) {
        if let Some(client) = self
            .client
            .take()
        {
            self.releases
                .send(CommandRelease::Client(client));
        }
        if let Some(session) = self
            .session
            .take()
        {
            self.releases
                .send(CommandRelease::Session(session, self.reason));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::task::{Context, Waker};

    use super::*;
    use crate::test_fixtures;
    use crate::test_fixtures::root::clients;

    #[test]
    fn adopting_a_prepared_client_pin_releases_without_retaining_again() {
        let core = test_fixtures::test_core();
        let client = clients::register_test_client(&core, b"prepared-pin");
        let command = core.command_borrow();
        let pin = command
            .clients()
            .pins()
            .retain(client);
        let pins = CommandPins::from_client_pin(command, pin);
        assert_eq!(pins.client(), Some(client));
        assert_eq!(
            command
                .clients()
                .with_clients(|clients| clients.client_pins(client)),
            Some(2)
        );
        drop(pins);
        command
            .command_state()
            .apply_releases(command);
        assert_eq!(
            command
                .clients()
                .with_clients(|clients| clients.client_pins(client)),
            Some(1)
        );
    }

    #[test]
    fn drop_defers_both_pin_releases_until_safe_boundary() {
        let core = test_fixtures::test_core();
        let client = clients::register_test_client(&core, b"pins");
        let session = clients::session(&core, b"pins");
        let command = core.command_borrow();
        let sessions = Sessions::new(command.mux());
        let pins = CommandPins::retain(command, Some(client), Some(session), b"command-pins-test");
        assert_eq!(pins.client(), Some(client));
        assert_eq!(
            command
                .clients()
                .with_clients(|clients| clients.client_pins(client)),
            Some(2)
        );
        assert!(
            sessions
                .take_reclaimable_session(session)
                .is_none(),
            "the command pins its session"
        );
        let mut context = Context::from_waker(Waker::noop());
        assert!(
            command
                .command_state()
                .poll_releases(&mut context)
                .is_pending()
        );
        // Destruction must work even while both domain stores are borrowed.
        command
            .clients()
            .with_clients(|_| {
                command
                    .mux()
                    .with_registry(|_| drop(pins));
            });
        assert!(
            command
                .command_state()
                .poll_releases(&mut context)
                .is_ready()
        );
        assert_eq!(
            command
                .clients()
                .with_clients(|clients| clients.client_pins(client)),
            Some(2)
        );
        command
            .command_state()
            .apply_releases(command);
        assert_eq!(
            command
                .clients()
                .with_clients(|clients| clients.client_pins(client)),
            Some(1)
        );
        assert!(
            sessions
                .take_reclaimable_session(session)
                .is_some(),
            "the final session pin was released"
        );
        assert!(
            command
                .command_state()
                .poll_releases(&mut context)
                .is_pending()
        );
    }
}

use soma_client::client_registry::ClientRegistry;
use soma_kernel::error::{Code, CommandError, Result};
use soma_kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
use soma_kernel::mux_id::WindowId;
use soma_kernel::target::FindFlags;
use soma_mux::model_registry::ModelRegistry;
use soma_platform::fnmatch;
use soma_text::strtonum;

use super::syntax::{client_target_matches, client_target_name};

/// Target selection over caller-owned registry borrows; relation chains never re-enter the root.
#[derive(Clone, Copy)]
pub(crate) struct TargetFinder<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> TargetFinder<'a> {
    /// Uses the caller's existing registry borrow for the entire lookup.
    pub(crate) fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// Finds an attached client by name or tty, accepting one trailing colon.
    pub(super) fn client_target(clients: &ClientRegistry, name: &[u8]) -> Option<ClientKey> {
        let name = client_target_name(name);
        clients
            .client_keys()
            .into_iter()
            .find(|&key| {
                let client = clients
                    .client(key)
                    .expect("active client is live");
                client
                    .session_key()
                    .is_some()
                    && client_target_matches(name, client.name(), client.tty_name())
            })
    }

    /// Resolves by ID, exact name, client, unique prefix, then unique pattern, in that order.
    pub(super) fn session_target(
        &self,
        clients: &ClientRegistry,
        name: &[u8],
        flags: FindFlags,
    ) -> Result<SessionKey> {
        if name.starts_with(b"$") {
            return self
                .registry
                .session_records()
                .key_by_id_text(name)
                .ok_or_else(|| CommandError::TargetMissing.into());
        }
        if let Some(key) = self
            .registry
            .session_key_by_name(name)
        {
            return Ok(key);
        }
        if let Some(client) = Self::client_target(clients, name) {
            let client = clients
                .client(client)
                .expect("matched client is live");
            return client
                .session_key()
                .ok_or_else(|| CommandError::TargetMissing.into());
        }
        if flags.contains(FindFlags::EXACT_SESSION) {
            return Err(CommandError::TargetMissing.into());
        }
        let matching = |pattern: bool| -> Result<SessionKey> {
            let mut found = None;
            for key in self
                .registry
                .targets()
                .session_keys()
            {
                let session = self
                    .registry
                    .session(key)
                    .expect("indexed session is live");
                let matches = if pattern {
                    fnmatch::matches(name, session.name(), false)
                } else {
                    session
                        .name()
                        .starts_with(name)
                };
                if matches {
                    if found.is_some() {
                        return Err(CommandError::TargetAmbiguous.into());
                    }
                    found = Some(key);
                }
            }
            found.ok_or_else(|| CommandError::TargetMissing.into())
        };
        match matching(false) {
            Err(error) if matches!(error.code(), Code::Command(CommandError::TargetMissing)) => matching(true),
            result => result,
        }
    }

    /// Resolves a public window ID with its `@` sigil.
    pub(super) fn window_id(&self, name: &[u8]) -> Option<WindowKey> {
        let digits = name.strip_prefix(b"@")?;
        let id = strtonum::strtonum(digits, 0, u32::MAX.into()).ok()?;
        self.registry
            .window_key_by_id(WindowId::new(id as u32))
    }

    /// Resolves a public pane ID with its `%` sigil.
    pub(super) fn pane_id(&self, name: &[u8]) -> Option<PaneKey> {
        self.registry
            .pane_key_by_id_text(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod ids {
        use super::*;

        /// Given an empty registry, when malformed or out-of-range IDs are resolved, then no object is found.
        #[test]
        fn malformed_ids_do_not_resolve() {
            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            core.mux_borrow()
                .with_registry(|registry| {
                    let finder = TargetFinder::new(registry);

                    // When / Then
                    for name in [b"4294967296".as_slice(), b"-1", b"bad", b"\xff"] {
                        assert_eq!(finder.window_id(name), None, "window ID {name:?}");
                        assert_eq!(finder.pane_id(name), None, "pane ID {name:?}");
                    }
                    assert_eq!(finder.window_id(b"@4294967296"), None);
                    assert_eq!(finder.pane_id(b"%4294967296"), None);
                });
        }
    }
}

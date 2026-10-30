//! Client-relative default targets and containing-pane lookup from tmux `cmd-find.c`.

use crate::client::{Client, ClientRegistry};
use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey};
use crate::kernel::target::ResolvedTarget;
use crate::mux::{ModelRegistry, SessionChoice};
use crate::process::PaneProcessRegistry;

/// Client/model/process queries over concrete stores borrowed only for this lookup.
#[must_use]
pub struct ClientTargets<'a> {
    models: &'a ModelRegistry,
    processes: &'a PaneProcessRegistry,
    clients: &'a ClientRegistry,
}

impl<'a> ClientTargets<'a> {
    /// Borrows the stores used by client-relative target selection; never invokes callbacks.
    pub fn new(
        models: &'a ModelRegistry,
        processes: &'a PaneProcessRegistry,
        clients: &'a ClientRegistry,
    ) -> Self {
        Self {
            models,
            processes,
            clients,
        }
    }

    /// Selects the attached client's current target, its containing session, or the best session.
    /// A containing pane selects its session's current window, not the pane's own window.
    /// Returns `None` when no fallback is usable (`cmd_find_from_client()`).
    ///
    /// # Panics
    /// Supplied client keys and selected model relationships must be live.
    #[must_use]
    pub fn client_target(&self, client: Option<ClientKey>, choice: SessionChoice) -> Option<ResolvedTarget> {
        let targets = self
            .models
            .targets();
        let Some(client) = client else {
            return targets.default_target(choice);
        };
        let client = self
            .clients
            .client(client)
            .expect("target client is live");
        let mut target = ResolvedTarget {
            session: client.session_key(),
            ..ResolvedTarget::EMPTY
        };
        if target
            .session
            .is_none()
        {
            let Some(inside) = self.inside_pane(client) else {
                return targets.default_target(choice);
            };
            target.window = self
                .models
                .pane(inside)
                .expect("inside pane is live")
                .window_key();
            if !targets.best_session_with_window(&mut target, choice) {
                return targets.default_target(choice);
            }
        }
        targets.use_session_current(&mut target);
        targets.log(&target, "cmd_find_from_client");
        Some(target)
    }

    /// Finds a containing pane by live tty first, then the client's `TMUX_PANE` value.
    ///
    /// # Panics
    /// Indexed panes must be live.
    #[must_use]
    pub(crate) fn inside_pane(&self, client: &Client) -> Option<PaneKey> {
        let panes = std::iter::successors(
            self.models
                .first_pane_key(),
            |&key| {
                let pane = self
                    .models
                    .pane(key)
                    .expect("indexed pane is live");
                self.models
                    .next_pane_key(pane.id())
            },
        );
        for key in panes {
            let record = self
                .processes
                .get(key);
            let has_fd = record.is_some_and(|record| {
                record
                    .io()
                    .descriptor()
                    .is_some()
            });
            let tty = record
                .map(|record| {
                    record
                        .process()
                        .tty()
                })
                .unwrap_or(bstr::BStr::new(b""));
            if has_fd && tty == client.tty_name() {
                return Some(key);
            }
        }
        let value = client
            .environ()
            .find(b"TMUX_PANE")?
            .value()?;
        self.models
            .pane_key_by_id_text(&value)
    }

    /// Uses an attached item client, otherwise the best client for its containing or best session.
    /// Port of `cmd_find_current_client()`; missing context returns `None`.
    ///
    /// # Panics
    /// Indexed model and client relationships must be live.
    #[must_use]
    pub fn current_client(&self, client: Option<ClientKey>) -> Option<ClientKey> {
        let client = client.and_then(|key| {
            self.clients
                .client(key)
        });
        if let Some(client) = client
            && client
                .session_key()
                .is_some()
        {
            return Some(
                client
                    .registry_identity()
                    .1,
            );
        }
        let inside = client.and_then(|client| self.inside_pane(client));
        let targets = self
            .models
            .targets();
        let best = match inside {
            Some(inside) => {
                let window = self
                    .models
                    .pane(inside)?
                    .window_key()?;
                let holding = targets
                    .session_keys()
                    .filter(|&key| {
                        self.models
                            .session_records()
                            .has_window(key, window)
                    });
                targets.best_session(holding, SessionChoice::MostRecent)
            }
            None => targets.best_session(targets.session_keys(), SessionChoice::MostRecent),
        };
        Self::best_client(self.models, self.clients, best?)
    }

    /// Selects the most recently active attached client, scoped to sessions with attached clients.
    /// Ties preserve client order; an unattached session permits clients from any session.
    ///
    /// # Panics
    /// The session and indexed clients must be live.
    #[must_use]
    pub fn best_client(
        models: &ModelRegistry,
        clients: &ClientRegistry,
        session: SessionKey,
    ) -> Option<ClientKey> {
        let session = models
            .session(session)
            .expect("target session is live");
        let mut best = None;
        for key in clients.client_keys() {
            let client = clients
                .client(key)
                .expect("active client is live");
            let Some(attached_to) = client.session_key() else {
                continue;
            };
            if session.attached() != 0 && Some(attached_to) != session.key() {
                continue;
            }
            let newer = match best {
                Some(best) => {
                    let other = clients
                        .client(best)
                        .expect("best client is live");
                    client.activity_time() > other.activity_time()
                }
                None => true,
            };
            if newer {
                best = Some(key);
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::ClientFixture;
    use crate::config::test_support::install_non_command_defaults;
    use crate::kernel::client_flags::ClientFlags;
    use crate::mux::test_support::indexed_session;

    #[test]
    fn best_client_filters_sessions_preserves_ties_and_ignores_detached_clients() {
        let fixture = ClientFixture::new();
        let (attached, other) = fixture
            .mux()
            .with_registry_mut(|registry| {
                let attached = indexed_session(registry, b"attached", 1, 1);
                let other = indexed_session(registry, b"other", 0, 2);
                (attached, other)
            });
        let mut keys = Vec::new();
        for (session, seconds) in [(attached, 1), (attached, 1), (other, 2)] {
            let key = fixture.client_with(b"", ClientFlags::empty(), Some(session));
            fixture
                .borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(key)
                        .unwrap()
                        .touch_activity(jiff::Timestamp::from_second(seconds).unwrap());
                });
            keys.push(key);
        }
        fixture
            .borrow()
            .with_registry_and_clients_mut(|models, clients| {
                assert_eq!(ClientTargets::best_client(models, clients, attached), Some(keys[0]));
                assert_eq!(ClientTargets::best_client(models, clients, other), Some(keys[2]));
                assert!(clients.detach_client(keys[2]));
                assert_eq!(ClientTargets::best_client(models, clients, other), Some(keys[0]));
            });
    }

    #[test]
    fn clientless_and_unknown_containing_pane_use_the_default_session() {
        let fixture = ClientFixture::new();
        let client = fixture.client(b"unattached");
        let session = fixture
            .mux()
            .with_registry_mut(|registry| indexed_session(registry, b"source", 0, 0));
        install_non_command_defaults(
            fixture
                .mux()
                .globals(),
        );
        let link = fixture
            .mux_fixture()
            .link_window(session, 7, b"window");
        fixture
            .mux()
            .with_registry_and_pane_process(|models, processes| {
                fixture
                    .borrow()
                    .with_clients(|clients| {
                        let targets = ClientTargets::new(models, processes, clients);
                        for client in [None, Some(client)] {
                            let target = targets
                                .client_target(client, SessionChoice::MostRecent)
                                .unwrap();
                            assert_eq!(target.session, Some(session));
                            assert_eq!(target.winlink, Some(link));
                            assert_eq!(target.index, Some(7));
                        }
                    });
            });
    }

    /// Containing-pane lookup chooses a session, then its current window, preserving the containing link index.
    #[test]
    fn inside_pane_uses_session_current_without_replacing_the_containing_link_index() {
        let fixture = ClientFixture::new();
        let mux = fixture.mux();
        let clients = fixture.borrow();
        let session = mux.with_registry_mut(|registry| indexed_session(registry, b"inside", 0, 0));
        install_non_command_defaults(mux.globals());
        let current = fixture
            .mux_fixture()
            .link_window(session, 7, b"current");
        let containing = fixture
            .mux_fixture()
            .link_window(session, 3, b"containing");
        let client = fixture.client(b"unattached");
        let (pane, pane_id, current_window) = mux.with_registry(|models| {
            let link = models
                .winlink(containing)
                .unwrap();
            let window = models
                .window(
                    link.window_key()
                        .unwrap(),
                )
                .unwrap();
            let pane = models
                .pane(
                    window
                        .active_key()
                        .unwrap(),
                )
                .unwrap();
            (
                pane.model_key(),
                pane.id(),
                models
                    .winlink(current)
                    .unwrap()
                    .window_key(),
            )
        });
        clients.with_clients_mut(|clients| {
            clients
                .client_mut(client)
                .unwrap()
                .environ_mut()
                .set(b"TMUX_PANE", pane_id.to_string(), false);
        });
        mux.with_registry_and_pane_process(|models, processes| {
            clients.with_clients(|clients| {
                let targets = ClientTargets::new(models, processes, clients);
                assert_eq!(
                    targets.inside_pane(
                        clients
                            .client(client)
                            .unwrap()
                    ),
                    Some(pane)
                );
                let target = targets
                    .client_target(Some(client), SessionChoice::MostRecent)
                    .unwrap();
                assert_eq!(target.session, Some(session));
                assert_eq!(target.winlink, Some(current));
                assert_eq!(target.window, current_window);
                assert_eq!(target.index, Some(3));
            });
        });
        let attached = fixture.client_with(b"attached", ClientFlags::empty(), Some(session));
        mux.with_registry_and_pane_process(|models, processes| {
            clients.with_clients(|clients| {
                let target = ClientTargets::new(models, processes, clients)
                    .client_target(Some(attached), SessionChoice::MostRecent)
                    .unwrap();
                assert_eq!(target.winlink, Some(current));
                assert_eq!(target.index, None);
            });
        });
    }

    /// Captures the shared state logger in a child so the process-global logger cannot affect other tests.
    #[test]
    fn derivation_logs_keep_their_bytes_and_order() {
        const CHILD: &str = "SOMA_TARGET_LOG_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let fixture = ClientFixture::new();
            let session = fixture
                .mux()
                .with_registry_mut(|registry| indexed_session(registry, b"source", 0, 0));
            install_non_command_defaults(
                fixture
                    .mux()
                    .globals(),
            );
            let link = fixture
                .mux_fixture()
                .link_window(session, 7, b"window");
            let client = fixture.client_with(b"client", ClientFlags::empty(), Some(session));
            crate::platform::log::log_add_level();
            crate::platform::log::log_open(b"targets");
            fixture
                .mux()
                .with_registry_and_pane_process(|models, processes| {
                    fixture
                        .borrow()
                        .with_clients(|clients| {
                            let window = models
                                .winlink(link)
                                .unwrap()
                                .window_key()
                                .unwrap();
                            let pane = models
                                .window(window)
                                .unwrap()
                                .panes()[1];
                            assert!(
                                models
                                    .targets()
                                    .pane_target(pane, SessionChoice::MostRecent)
                                    .is_some()
                            );
                            let targets = ClientTargets::new(models, processes, clients);
                            assert!(
                                targets
                                    .client_target(None, SessionChoice::MostRecent)
                                    .is_some()
                            );
                            assert!(
                                targets
                                    .client_target(Some(client), SessionChoice::MostRecent)
                                    .is_some()
                            );
                        });
                });
            crate::platform::log::log_close();
            return;
        }
        let root = soma_test_harness::new_run_root("target-logs");
        let output = soma_test_harness::run_child(
            &root,
            CHILD,
            "client::client_targets::tests::derivation_logs_keep_their_bytes_and_order",
        );
        assert!(
            output
                .status
                .success(),
            "child failed: {output:?}"
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        let log = soma_test_harness::child_log(&root, "tmux-targets-");
        let messages: Vec<_> = log
            .lines()
            .map(|line| {
                line.split_once(' ')
                    .unwrap()
                    .1
            })
            .collect();
        let expected: Vec<_> = [
            ("cmd_find_from_window", 0, "7"),
            ("cmd_find_from_pane", 1, "7"),
            ("cmd_find_from_nothing", 0, "7"),
            ("cmd_find_from_client", 0, "none"),
        ]
        .into_iter()
        .flat_map(|(prefix, pane, index)| {
            [
                format!("{prefix}: s=$0 source"),
                format!("{prefix}: wl=7 1 w=@0 window"),
                format!("{prefix}: wp=%{pane}"),
                format!("{prefix}: idx={index}"),
            ]
        })
        .collect();
        assert_eq!(messages, expected);
    }
}

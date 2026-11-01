use soma_client::client::Client;
use soma_client::client_state::ClientState;
use soma_client::client_view::ClientView;
use soma_config::options::option_owner::OptionOwner;
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_state::DeadlineState;
use soma_emulator::input::parser::reply_dispatch::{InputReply, input_request_reply};
use soma_emulator::input_borrow::InputBorrow;
use soma_events::payload::notification::Notification;
use soma_format::format_borrow::FormatBorrow;
use soma_kernel::colour::colour::Colour;
use soma_kernel::key::key::Key;
use soma_kernel::model_key::ClientKey;
use soma_mux::options::option_view::OptionView;
use soma_mux::session::sessions::Sessions;
use soma_runtime::flow::write_protocol::ResourceEpoch;
use soma_tty::client_tty::tty::TtyFlags;
use soma_tty::client_tty::tty_command_context::TtyOutputCommand;
use soma_tty::keys::tty_keys::{DecodedTerminalStep, ReplyAction, TerminalSequenceCommit, TtyKeys};
use soma_tty::terminal_key_input::TerminalKeyInput;

use super::server_borrow::ServerBorrow;
use crate::buffer::BufferUseCase;
use crate::{client_appearance, client_requests, client_terminal, event_dispatch, pane_focus};

/// Synchronous terminal-input orchestration, with all borrows released before request and buffer notifications.
#[derive(Clone, Copy)]
pub struct TerminalInput<'a> {
    server: ServerBorrow<'a>,
    input: InputBorrow<'a>,
    client: ClientKey,
}

/// A synchronous command-dispatch boundary; input remains queued until its token is finished.
#[must_use]
pub struct TerminalStep {
    event: Option<TerminalKeyInput>,
    drain: TerminalDrain,
}

impl TerminalStep {
    /// Transfers the optional key and one-shot drain authority without retaining input borrows.
    pub fn into_parts(self) -> (Option<TerminalKeyInput>, TerminalDrain) {
        (self.event, self.drain)
    }
}

/// One-shot drain authority for the original client and terminal epoch, never a retained borrow.
#[must_use]
pub struct TerminalDrain {
    client: ClientKey,
    source: Option<ResourceEpoch>,
    size: usize,
}

/// Terminal-parser updates applied by client identity after input processing.
/// Carries no borrowed terminal/model state; focus variants may publish events
/// that re-enter client lifecycle, while SessionTheme updates the attached session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TtyClientUpdate {
    SessionTheme,
    FocusIn,
    FocusOut,
    Features,
    Invalidate,
}

impl<'a> TerminalInput<'a> {
    /// Assembles terminal input without borrowing stores or sampling decoder policy.
    pub fn new(server: ServerBorrow<'a>, input: InputBorrow<'a>, client: ClientKey) -> Self {
        Self {
            server,
            input,
            client,
        }
    }

    /// Projects a live view of this client without retaining its owner.
    pub fn view(self) -> ClientView<'a> {
        ClientView::new(
            self.server
                .clients(),
            self.client,
        )
    }

    /// Binds the live global option view without sampling its values.
    pub fn options(self) -> OptionView<'a> {
        self.server
            .formats()
            .options(OptionOwner::Global)
    }

    /// Assembles decoder tables and deadlines at their point of use.
    pub fn keys(self) -> TtyKeys<'a> {
        let mux = self
            .server
            .mux();
        let clients = self
            .server
            .clients();
        TtyKeys::new(mux.deadlines(), mux.widths(), clients.characters())
    }

    /// Projects formatter inputs through the server bundle.
    pub fn format(self) -> FormatBorrow<'a> {
        self.server
            .formats()
    }

    /// Projects the ordinary synchronous buffer use case.
    pub fn buffers(self) -> BufferUseCase<'a> {
        self.server
            .buffer_use_case()
    }

    /// Returns live client storage through the server bundle.
    pub fn clients(self) -> &'a ClientState {
        self.server
            .clients()
            .clients()
    }

    /// Returns shared deadline state through the server bundle.
    pub fn deadlines(self) -> &'a DeadlineState {
        self.server
            .mux()
            .deadlines()
    }

    /// Cancels the completed key's timer, commits its reply, then applies focus before returning to app.
    /// No client or terminal borrow crosses the command-dispatch boundary; partial input stays queued.
    pub fn prepare(&self) -> Option<TerminalStep> {
        let (step, source) = self.decode()?;
        self.reply(step.reply);
        if let Some(event) = &step.event {
            let update = match event.key() {
                Key::FOCUS_OUT => Some(TtyClientUpdate::FocusOut),
                Key::FOCUS_IN => Some(TtyClientUpdate::FocusIn),
                _ => None,
            };
            if let Some(update) = update {
                self.update_from_tty(update);
            }
        }
        Some(TerminalStep {
            event: step.event,
            drain: TerminalDrain {
                client: self.client,
                source,
                size: step.size,
            },
        })
    }

    /// Consumes the authority after command dispatch, rejecting removed clients and replaced terminal epochs.
    pub fn finish(&self, token: TerminalDrain) {
        if token.client != self.client {
            return;
        }
        self.clients()
            .assert_registry_unborrowed();
        let mut clients = self
            .clients()
            .registry()
            .borrow_mut();
        let Some(client) = clients.client_mut(token.client) else {
            return;
        };
        let tty = client.tty_mut();
        if tty
            .native()
            .source()
            != token.source
        {
            return;
        }
        let (_, _, _, input) = tty.key_decoder_parts();
        input.drain(..token.size);
    }

    /// Sets or clears expiry at the app-owned decode loop's boundaries, not around the whole deadline turn.
    pub fn set_key_expired(&self, expired: bool) {
        self.clients()
            .assert_registry_unborrowed();
        let mut clients = self
            .clients()
            .registry()
            .borrow_mut();
        if let Some(client) = clients.client_mut(self.client) {
            let native = client
                .tty_mut()
                .native_mut();
            native.set_key_expired(expired);
        }
    }

    /// Samples escape-time only for a partial sequence, then completes the decoder under short terminal borrows.
    fn decode(&self) -> Option<(DecodedTerminalStep, Option<ResourceEpoch>)> {
        self.clients()
            .assert_registry_unborrowed();
        let (mut prepared, name, source) = {
            let mut clients = self
                .clients()
                .registry()
                .borrow_mut();
            let client = clients.client_mut(self.client)?;
            let name = client
                .name()
                .to_vec();
            let has_session = client
                .session_key()
                .is_some();
            let tty = client.tty_mut();
            let source = tty
                .native()
                .source();
            let prepared = self
                .keys()
                .prepare_key(tty, &name, has_session)?;
            (prepared, name, source)
        };
        if prepared.is_partial() {
            // C narrows escape-time before the decoder applies the query/paste minimum.
            let escape_time = self
                .options()
                .number(b"escape-time") as i32;
            prepared = self
                .view()
                .update(|client| {
                    let pending = !client
                        .input_requests_mut()
                        .is_empty();
                    self.keys()
                        .expire_partial_key(client.tty_mut(), &name, pending, escape_time)
                })?;
        }
        Some(
            self.view()
                .update(|client| {
                    let step = self
                        .keys()
                        .take_key(client.tty_mut(), prepared, &name);
                    (step, source)
                }),
        )
    }

    /// Executes request, feature, colour and mouse replies synchronously before focus or key dispatch.
    /// Request callbacks may remove the client; every subsequent terminal commit resolves its live identity again.
    pub(crate) fn reply(&self, action: ReplyAction) {
        match action {
            ReplyAction::None => {}
            ReplyAction::Clipboard {
                bytes,
                selection,
            } => self.clipboard_reply(bytes, selection),
            ReplyAction::Palette {
                index,
                colour,
            } => {
                let _ = input_request_reply(
                    self.input,
                    self.client,
                    InputReply::Palette {
                        index,
                        colour,
                    },
                );
            }
            ReplyAction::Sequence {
                kind,
                flags,
                bytes,
            } => {
                let commit = self
                    .view()
                    .update(|client| {
                        let name = client
                            .name()
                            .to_vec();
                        TtyKeys::apply_sequence_reply(client.terminal_mut(), kind, flags, bytes, &name)
                    });
                self.sequence_reply(commit);
            }
            ReplyAction::Colours {
                flags,
                foreground,
                background,
            } => self.colour_reply(flags, foreground, background),
            ReplyAction::Mouse {
                x,
                y,
                button,
            } => {
                self.view()
                    .update(|client| {
                        client
                            .tty_mut()
                            .record_mouse(x, y, button)
                    });
            }
        }
    }

    /// Publishes the complete colour snapshot before theme callbacks; unchanged colours still update session theme.
    fn colour_reply(&self, flags: TtyFlags, foreground: Option<Colour>, background: Option<Colour>) {
        self.clients()
            .assert_registry_unborrowed();
        let changed = {
            let mut clients = self
                .clients()
                .registry()
                .borrow_mut();
            let Some(client) = clients.client_mut(self.client) else {
                return;
            };
            client
                .tty_mut()
                .record_colours(flags, foreground, background)
        };
        if changed {
            client_appearance::update_theme_colours(self.format(), self.client);
        }
        self.update_from_tty(TtyClientUpdate::SessionTheme);
    }

    /// Applies feature output before HAVE_*; size invalidates independently and never marks a device reply received.
    fn sequence_reply(&self, commit: TerminalSequenceCommit) {
        match commit {
            TerminalSequenceCommit::Features {
                update,
                received,
            } => {
                if update {
                    self.update_from_tty(TtyClientUpdate::Features);
                }
                self.view()
                    .update(|client| {
                        client
                            .tty_mut()
                            .insert_flags(received)
                    });
            }
            TerminalSequenceCommit::Size {
                invalidate,
            } => {
                if invalidate {
                    self.update_from_tty(TtyClientUpdate::Invalidate);
                }
            }
        }
    }

    /// Applies terminal reports by stable identity; focus notifications may remove the client.
    /// Focus-in publishes before refreshing window focus, focus-out refreshes first (`tty-keys.c`).
    fn update_from_tty(&self, update: TtyClientUpdate) {
        let server = self.server;
        let clients = server.clients();
        let key = self.client;
        if !clients.with_clients(|clients| {
            clients
                .client(key)
                .is_some()
        }) {
            return;
        }
        match update {
            TtyClientUpdate::Features => client_terminal::update_features(server, key),
            TtyClientUpdate::Invalidate => {
                clients
                    .output()
                    .send(key, TtyOutputCommand::Invalidate);
            }
            TtyClientUpdate::SessionTheme => {
                let session = self
                    .view()
                    .read(Client::session_key);
                if let Some(session) = session {
                    Sessions::new(server.mux()).theme_changed(session);
                }
            }
            TtyClientUpdate::FocusIn => {
                self.view()
                    .update(|client| client.set_focused(true));
                event_dispatch::fire(
                    server,
                    Notification::ClientFocusIn(client_requests::client_notification(server, key)),
                );
                let window = clients.with_registry_and_clients(|models, clients| {
                    clients
                        .client_current_window(models, key)
                        .and_then(|window| window.key())
                });
                pane_focus::update_window_focus(server, window);
            }
            TtyClientUpdate::FocusOut => {
                let window = clients.with_registry_and_clients_mut(|models, clients| {
                    let client = clients
                        .client_mut(key)
                        .expect("focus client disappeared");
                    client.set_focused(false);
                    clients
                        .client_current_window(models, key)
                        .and_then(|window| window.key())
                });
                pane_focus::update_window_focus(server, window);
                event_dispatch::fire(
                    server,
                    Notification::ClientFocusOut(client_requests::client_notification(server, key)),
                );
            }
        }
    }

    /// Satisfies request owners and publishes captures before rechecking and completing an explicit query.
    fn clipboard_reply(&self, bytes: Vec<u8>, selection: u8) {
        let captured = input_request_reply(
            self.input,
            self.client,
            InputReply::Clipboard {
                bytes: &bytes,
                selection,
            },
        );
        if let Some(captured) = captured {
            self.buffers()
                .add(None, captured);
        }

        // Request owners and synchronous buffer sinks may have changed the client or query.
        self.clients()
            .assert_registry_unborrowed();
        let queried = {
            let clients = self
                .clients()
                .registry()
                .borrow();
            clients
                .client(self.client)
                .is_some_and(|client| {
                    client
                        .tty()
                        .flags()
                        .contains(TtyFlags::OSC52_QUERY)
                })
        };
        if !queried {
            return;
        }
        self.buffers()
            .add(None, bytes);

        // Storage notifications must observe the outstanding query and deadline.
        self.clients()
            .assert_registry_unborrowed();
        let mut clients = self
            .clients()
            .registry()
            .borrow_mut();
        if let Some(client) = clients.client_mut(self.client) {
            let tty = client.tty_mut();
            tty.cancel_deadline(self.deadlines(), DeadlineKind::TtyClipboard);
            tty.remove_flags(TtyFlags::OSC52_QUERY);
        }
    }
}

#[cfg(test)]
mod tests {
    /// Key expiry spans clipboard storage notifications, but ends only after the completed reply is drained.
    #[test]
    fn key_expiry_wraps_clipboard_reply_and_input_drain() {
        use std::fs::File;
        use std::rc::Rc;

        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_runtime::flow::transport_progress::TransportProgress;
        use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
        use soma_tty::client_tty::tty::TtyFlags;

        use crate::event_dispatch::{self, SinkExecutor};
        use crate::test_fixtures::{self as S, PaneFixture};

        const WIRE: &[u8] = b"\x1b]52;c;eA==\x07";
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            |server, _notification| {
                S::record_tag(server, b"clipboard");
                server
                    .clients()
                    .with_clients_mut(|clients| {
                        let key = clients.client_keys()[0];
                        let tty = clients
                            .client_mut(key)
                            .unwrap()
                            .tty_mut();
                        assert!(
                            tty.flags()
                                .contains(TtyFlags::OSC52_QUERY)
                        );
                        assert!(
                            !tty.flags()
                                .contains(TtyFlags::KEY_TIMER)
                        );
                        assert_eq!(
                            tty.key_decoder_parts()
                                .3,
                            WIRE
                        );
                    });
            },
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let fixture = PaneFixture::with_sinks(1, &SINKS);
        let server = fixture
            .fixture()
            .borrow();
        let key = server
            .clients()
            .with_clients(|clients| clients.client_keys()[0]);
        // Key and clipboard timers belong to the terminal's registered resource epoch.
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::fd(
                File::open("/dev/null")
                    .unwrap()
                    .into(),
            ))
            .unwrap();
        let source = resources
            .source(resource)
            .unwrap();
        server
            .clients()
            .with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(key)
                    .unwrap()
                    .tty_mut();
                tty.native_mut()
                    .register(source, Rc::new(TransportProgress::default()));
                tty.insert_flags(TtyFlags::OSC52_QUERY | TtyFlags::KEY_TIMER);
                tty.feed_input(WIRE);
            });
        let events = Events::new(
            server
                .events()
                .dispatch(),
        );
        let sink = events.add_sink(b"paste-buffer-changed", SinkKind::HookEvent);

        server.with_terminal_input(key, |input| input.set_key_expired(true));
        while S::terminal_input_next(server, key) {}
        server.with_terminal_input(key, |input| input.set_key_expired(false));

        assert_eq!(S::tags(server), [b"clipboard".to_vec()]);
        server
            .clients()
            .with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(key)
                    .unwrap()
                    .tty_mut();
                assert!(
                    !tty.flags()
                        .contains(TtyFlags::OSC52_QUERY)
                );
                assert!(
                    tty.key_decoder_parts()
                        .3
                        .is_empty()
                );
            });
        let formats = server.formats();
        let buffer = formats
            .buffers()
            .get_top()
            .unwrap();
        assert_eq!(buffer.data(), b"x");
        events.remove_sink(sink);
    }

    mod input_dispatch {
        use soma_kernel::colour::colour::Colour;
        use soma_tty::client_tty::tty::TtyFlags;
        use soma_tty::keys::tty_keys::ReplyAction;

        use crate::test_fixtures::client_tty::Fixture;

        /// Given sequential colour replies, when committed, then flags and colours follow each complete snapshot.
        #[test]
        fn colour_replies_commit_foreground_background_and_wait_flags_together() {
            use soma_config::options;
            // Given
            let fixture = Fixture::new();
            let server = fixture
                .fixture()
                .borrow();
            let theme = options::table::OPTIONS_TABLE
                .iter()
                .find(|entry| entry.name == "theme")
                .unwrap();
            let globals = server
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(theme, None);
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"theme", 1);
            let foreground = Some(Colour::Rgb(0x12, 0x34, 0x56));
            let background = Some(Colour::Rgb(0x65, 0x43, 0x21));
            // When / Then
            for (flags, fg, bg) in [
                (TtyFlags::WAIT_BACKGROUND | TtyFlags::HAVE_DA, foreground, None),
                (TtyFlags::HAVE_DA, foreground, background),
                (TtyFlags::HAVE_DA | TtyFlags::HAVE_SYNC, None, background),
            ] {
                server.with_terminal_input(fixture.client_key(), |input| {
                    input.reply(ReplyAction::Colours {
                        flags,
                        foreground: fg,
                        background: bg,
                    });
                });
                fixture.with_registered_tty(|tty| {
                    assert_eq!(tty.flags(), flags, "reply flags {flags:?}");
                    assert_eq!(tty.reported_colours(), (fg, bg), "reply colours {fg:?}, {bg:?}");
                });
            }
        }
    }
}

use soma_command::command_borrow::CommandBorrow;
use soma_config::options::option_owner::OptionOwner;
use soma_emulator::keys::{UnencodableKey, input_key_pane};
use soma_emulator::screen::screen::{Screen, ScreenMode};
use soma_kernel::key::key::{Key, KeyType};
use soma_kernel::model_key::{ClientKey, PaneKey};
use soma_kernel::mouse::MouseEvent;
use soma_mux::window::panes::Panes;
use soma_ui::mode::descriptor::ModeKeyArgs;
use soma_ui::mode::modes::Modes;

/// Pane key input borrowed for one synchronous application or mode dispatch.
/// Object keys do not pin their owners; mouse mutations remain visible to the caller.
pub struct PaneKeyInput<'a> {
    client: Option<ClientKey>,
    key: Key,
    mouse: Option<&'a mut MouseEvent>,
}

impl<'a> PaneKeyInput<'a> {
    /// Bundles one key for `send_key`; `mouse` is required for mouse keys and stays visible to the caller.
    pub fn new(client: Option<ClientKey>, key: Key, mouse: Option<&'a mut MouseEvent>) -> Self {
        Self {
            client,
            key,
            mouse,
        }
    }
}

/// Routes real and injected keys to the current mode or application, as in `window_pane_key()`.
/// Missing mouse events fail before owner lookup. Modes take priority over application gates;
/// only non-mouse application keys synchronize, and only source encoding errors propagate.
pub fn send_key(
    command: CommandBorrow<'_>,
    pane: PaneKey,
    input: PaneKeyInput<'_>,
) -> Result<(), UnencodableKey> {
    let key = input.key;
    if key.is_mouse()
        && input
            .mouse
            .is_none()
    {
        return Err(UnencodableKey);
    }

    // Modes receive input even without an application endpoint or with INPUTOFF set.
    let formats = command.formats();
    let ui = command.ui();
    let mode_active = formats
        .pane_mode_facts(pane)
        .expect("key routing pane disappeared")
        .active;
    if mode_active {
        if !key.is_type(KeyType::MouseMove)
            && input
                .client
                .is_some()
        {
            Modes::new(ui).with_current(pane, |mode| {
                super::mode::dispatch::key(
                    command,
                    mode,
                    ModeKeyArgs {
                        client: input.client,
                        key: key.without_flags(),
                        mouse: input.mouse,
                    },
                );
            });
        }
        return Ok(());
    }

    let panes = Panes::new(command.mux());
    if !panes.accepts_application_input(pane) {
        return Ok(());
    }
    write_application_key(
        command,
        pane,
        key,
        input
            .mouse
            .as_deref(),
    )?;

    // Each peer uses its own application encoding; its failure must not reject the source key.
    if key.is_mouse()
        || formats
            .options(OptionOwner::Pane(pane))
            .number(b"synchronize-panes")
            == 0
    {
        return Ok(());
    }
    for peer in panes.synchronized_panes(pane, |key| ui.pane_mode_active(key)) {
        if formats
            .options(OptionOwner::Pane(peer))
            .number(b"synchronize-panes")
            != 0
        {
            let _ = write_application_key(command, peer, key, None);
        }
    }
    Ok(())
}

/// Samples each destination at its encoding point and writes chunks after model/screen borrows end.
fn write_application_key(
    command: CommandBorrow<'_>,
    pane_key: PaneKey,
    key: Key,
    mouse: Option<&MouseEvent>,
) -> Result<(), UnencodableKey> {
    let mux = command.mux();
    let server = command.server();
    let pane_id = mux.with_registry(|registry| {
        registry
            .pane(pane_key)
            .expect("key input pane disappeared")
            .id()
    });
    let mode = server
        .visible_screens()
        .read(pane_key, Screen::mode)
        .expect("key input pane disappeared");
    let mouse = mouse.filter(|mouse| {
        key.is_mouse()
            && mouse.pane_id == Some(pane_id)
            && !mouse.ignore
            && mode.intersects(ScreenMode::ALL_MOUSE_MODES)
    });
    let mouse = mouse.and_then(|mouse| {
        mux.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("mouse pane disappeared");
            let position = pane.mouse_position(mouse, false)?;
            let window_key = pane
                .window_key()
                .expect("mouse pane has a window");
            let window = registry
                .window_storage(window_key)
                .expect("mouse pane window is registered");
            pane.is_visible(window)
                .then_some((mouse, position))
        })
    });
    input_key_pane(
        server.with_input(None, |input| {
            input
                .emulator()
                .settings()
        }),
        command
            .clients()
            .characters(),
        pane_id,
        mode,
        key,
        mouse,
        &mut |bytes| {
            mux.with_pane_process_mut(pane_key, |record| {
                record
                    .io_mut()
                    .write(bytes)
            });
        },
    )
}

/// Port of `window_pane_paste()`: a pane in a mode drops pasted bytes before any application gate;
/// otherwise the mux paste rule decides acceptance and synchronized fan-out.
pub(crate) fn paste(command: CommandBorrow<'_>, pane: PaneKey, key: Key, bytes: &[u8]) {
    let formats = command.formats();
    let mode_active = formats
        .pane_mode_facts(pane)
        .expect("paste pane disappeared")
        .active;
    if mode_active {
        return;
    }
    Panes::new(command.mux()).paste(pane, key, bytes, |key| {
        command
            .ui()
            .pane_mode_active(key)
    });
}

#[cfg(test)]
mod tests {

    /// Synchronized paste skips a peer's mode, but reaches that same opted-in peer after mode exit.
    #[test]
    fn synchronized_paste_skips_a_peer_in_a_mode() {
        use std::fs;

        use soma_kernel::key::key::Key;
        use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
        use soma_server::pane_mode;
        use soma_test_harness::local_runtime;
        use soma_ui::mode::clock::clock_mode::WINDOW_CLOCK_MODE;

        use crate::mode::entry::ModeEntry;
        use crate::test_fixtures;
        use crate::test_fixtures::root;

        local_runtime::run_local(|| async {
            let core = test_fixtures::shared_core();
            let mux = core.mux_borrow();
            let (_, source, peer) = root::split_window(&core, 41, 5);
            for pane in [source, peer] {
                let file = fs::File::open("/dev/null").unwrap();
                mux.with_pane_process_mut(pane, |record| {
                    record
                        .io_mut()
                        .install_endpoint(NativeEndpoint::create(file.into(), false, true));
                });
                mux.with_registry_mut(|models| {
                    let pane = models
                        .pane_mut(pane)
                        .unwrap();
                    pane.options_mut()
                        .set_number(b"synchronize-panes", 1);
                });
            }
            let pending = |pane| {
                mux.with_pane_process_mut(pane, |record| {
                    let endpoint = record
                        .io_mut()
                        .endpoint_mut()
                        .unwrap();
                    endpoint.pending_write_bytes()
                })
            };
            assert!(ModeEntry::new(core.command_borrow()).set_pane(
                peer,
                None,
                &WINDOW_CLOCK_MODE,
                None,
                None,
                None
            ));
            super::paste(core.command_borrow(), source, Key::from_char('p'), b"dropped");
            assert_eq!(pending(source), Some(7));
            assert_eq!(pending(peer), Some(0));

            pane_mode::reset_pane(core.server_borrow(), peer);
            super::paste(core.command_borrow(), source, Key::from_char('p'), b"written");
            assert_eq!(pending(source), Some(14));
            assert_eq!(pending(peer), Some(7));
        })
        .unwrap();
    }

    /// An otherwise writable application endpoint receives no paste bytes while a mode owns input.
    #[test]
    fn paste_is_dropped_while_a_mode_is_active() {
        use std::fs;

        use soma_kernel::key::key::Key;
        use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
        use soma_server::pane_mode;
        use soma_test_harness::local_runtime;
        use soma_ui::mode::clock::clock_mode::WINDOW_CLOCK_MODE;

        use crate::mode::entry::ModeEntry;
        use crate::test_fixtures::root;

        local_runtime::run_local(|| async {
            let fixture = root::PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let pane = fixture.pane();
            let file = fs::File::open("/dev/null").unwrap();
            mux.with_pane_process_mut(pane, |record| {
                record
                    .io_mut()
                    .install_endpoint(NativeEndpoint::create(file.into(), false, true));
            });
            assert!(ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                None,
                &WINDOW_CLOCK_MODE,
                None,
                None,
                None
            ));
            super::paste(core.command_borrow(), pane, Key::from_char('p'), b"dropped");
            assert_eq!(
                mux.with_pane_process_mut(pane, |record| {
                    record
                        .io_mut()
                        .endpoint_mut()
                        .unwrap()
                        .pending_write_bytes()
                }),
                Some(0)
            );
            pane_mode::reset_pane(core.server_borrow(), pane);
            super::paste(core.command_borrow(), pane, Key::from_char('p'), b"written");
            assert_eq!(
                mux.with_pane_process_mut(pane, |record| {
                    record
                        .io_mut()
                        .endpoint_mut()
                        .unwrap()
                        .pending_write_bytes()
                }),
                Some(7)
            );
        })
        .unwrap();
    }

    mod key_routing {
        use soma_emulator::keys::UnencodableKey;
        use soma_kernel::geometry::Size;
        use soma_kernel::key::key::Key;
        use soma_mux::window::flags::PaneFlags;

        use super::super::{PaneKeyInput, send_key};
        use crate::test_fixtures;
        use crate::test_fixtures::root;

        /// Given an input-disabled pane, when an ordinary key arrives, then it stays disabled and ignores it.
        #[test]
        fn input_disabled_panes_preserve_their_flags() {
            // Given
            let core = test_fixtures::test_core();
            let pane = root::pane(&core, Size::default());
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .pane_mut(pane)
                        .unwrap()
                        .insert_flags(PaneFlags::INPUTOFF);
                });

            // When
            let result = send_key(core.command_borrow(), pane, application_key(Key::from_char('x')));

            // Then
            assert_eq!(result, Ok(()), "disabled input is ignored, not rejected");
            assert!(
                core.mux_borrow()
                    .with_registry(|registry| registry
                        .pane(pane)
                        .unwrap()
                        .flags()
                        .contains(PaneFlags::INPUTOFF)),
                "key routing must preserve input-off"
            );
        }

        /// Given a registered pane without a PTY, when ordinary input arrives, then it is ignored.
        #[test]
        fn an_endpointless_pane_ignores_ordinary_keys() {
            // Given
            let core = test_fixtures::test_core();
            let pane = root::pane(&core, Size::default());

            // When
            let result = send_key(core.command_borrow(), pane, application_key(Key::from_char('x')));

            // Then
            assert_eq!(result, Ok(()), "a missing PTY must not reject an ordinary key");
        }

        /// Given a mouse key without its event, when routed, then it is rejected before pane lookup.
        #[test]
        fn a_mouse_key_requires_its_event() {
            // Given
            let core = test_fixtures::test_core();
            let absent = test_fixtures::test_core();
            let pane = root::pane(&absent, Size::default());

            // When
            let result = send_key(core.command_borrow(), pane, application_key(Key::MOUSE));

            // Then
            assert_eq!(result, Err(UnencodableKey), "mouse input without an event is invalid");
        }

        /// A key sent directly to the application, without a client or mouse event.
        fn application_key(key: Key) -> PaneKeyInput<'static> {
            PaneKeyInput::new(None, key, None)
        }
    }
}

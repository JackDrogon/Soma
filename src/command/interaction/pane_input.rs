use crate::command::CommandBorrow;
use crate::config::options::OptionOwner;
use crate::emulator::keys::{UnencodableKey, input_key_pane};
use crate::emulator::screen::{Screen, ScreenMode};
use crate::kernel::key::{Key, KeyType};
use crate::kernel::model_key::PaneKey;
use crate::kernel::mouse::MouseEvent;
use crate::mux::pane_input_modes::PaneKeyInput;
use crate::mux::window::Panes;
use crate::ui::mode::Modes;
use crate::ui::mode::descriptor::ModeKeyArgs;

/// Routes real and injected keys to the current mode or application, as in `window_pane_key()`.
/// Missing mouse events fail before owner lookup. Modes take priority over application gates;
/// only non-mouse application keys synchronize, and only source encoding errors propagate.
pub(crate) fn send_key(
    command: CommandBorrow<'_>,
    pane: PaneKey,
    input: PaneKeyInput<'_>,
) -> std::result::Result<(), UnencodableKey> {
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
) -> std::result::Result<(), UnencodableKey> {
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
    use crate::ui::test_support as U;

    /// Synchronized paste skips a peer's mode, but reaches that same opted-in peer after mode exit.
    #[test]
    fn synchronized_paste_skips_a_peer_in_a_mode() {
        use crate::emulator::screen::Screen;
        use crate::kernel::key::Key;
        use crate::runtime::test_support::pending_endpoint;

        let core = crate::command::test_support::shared_core();
        let mux = core.mux_borrow();
        let (_, source, peer) = crate::command::test_support::root::split_window(&core, 41, 5);
        for pane in [source, peer] {
            let file = std::fs::File::open("/dev/null").unwrap();
            mux.with_pane_process_mut(pane, |record| {
                record
                    .io_mut()
                    .install_endpoint(*pending_endpoint(file.into(), false, true));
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
        crate::ui::mode::test_support::install_mode_screen(core.ui_borrow(), peer, Screen::default());
        super::paste(core.command_borrow(), source, Key::from_char('p'), b"dropped");
        assert_eq!(pending(source), Some(7));
        assert_eq!(pending(peer), Some(0));

        core.ui_borrow()
            .with_pane_ui_mut(peer, |ui| {
                let id = ui.remove_mode_from_stack(0);
                drop(U::pane_ui::take_mode_entry(ui, id));
            });
        super::paste(core.command_borrow(), source, Key::from_char('p'), b"written");
        assert_eq!(pending(source), Some(14));
        assert_eq!(pending(peer), Some(7));
    }

    /// An otherwise writable application endpoint receives no paste bytes while a mode owns input.
    #[test]
    fn paste_is_dropped_while_a_mode_is_active() {
        use crate::emulator::screen::Screen;
        use crate::kernel::key::Key;
        use crate::runtime::test_support::pending_endpoint;

        let fixture = crate::command::test_support::root::PaneFixture::new(0);
        let core = fixture.core();
        let mux = core.mux_borrow();
        let pane = fixture.pane();
        let file = std::fs::File::open("/dev/null").unwrap();
        mux.with_pane_process_mut(pane, |record| {
            record
                .io_mut()
                .install_endpoint(*pending_endpoint(file.into(), false, true));
        });
        crate::ui::mode::test_support::install_mode_screen(core.ui_borrow(), pane, Screen::default());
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
        core.ui_borrow()
            .with_pane_ui_mut(pane, |ui| {
                let id = ui.remove_mode_from_stack(0);
                drop(U::pane_ui::take_mode_entry(ui, id));
            });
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
    }
}

use soma_config::options::option_owner::OptionOwner;
use soma_emulator::input_effects::{InputEffect, InputEffects};
use soma_emulator::input_notifications::InputNotice;
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_events::payload::window_notifications::{
    prepare_input_activity, prepare_input_bell, prepare_input_command, prepare_input_set_clipboard,
    prepare_input_shell_prompt, prepare_input_title_changed,
};
use soma_kernel::invalidation::Invalidation;
use soma_kernel::model_key::{PaneKey, WindowKey};
use soma_kernel::target::ResolvedTarget;
use soma_mux::alerts::{AlertFlags, Alerts};
use soma_mux::target_navigator::SessionChoice;

use crate::server_actions::ServerActions;
use crate::server_borrow::ServerBorrow;
use crate::{event_dispatch, window_name};

/// Executes a use case's ordered input effects with every parser, screen and model borrow released.
/// Notice preparation and delivery stay adjacent; neither effects nor invalidations are coalesced.
///
/// # Panics
/// Panics on a held model borrow in debug builds or if an effect's required live model is absent.
pub(crate) fn flush(server: ServerBorrow<'_>, effects: &mut InputEffects) {
    let mux = server.mux();
    mux.mux()
        .assert_registry_unborrowed();
    for effect in effects.drain() {
        match effect {
            InputEffect::Notice(notice) => fire_notice(server, notice),
            InputEffect::QueueBell(window) => Alerts::new(mux).queue(window, AlertFlags::BELL),
            InputEffect::Rename {
                window,
                name,
            } => rename(server, window, &name),
            InputEffect::Invalidate(invalidation) => invalidate(server, invalidation),
        }
    }
}

/// Resolves the original most-recent-session policy only when constructing a notice that needs it.
///
/// # Panics
/// The pane must still be registered and belong to a live window.
fn target_from_pane(server: ServerBorrow<'_>, pane: PaneKey) -> ResolvedTarget {
    server
        .mux()
        .with_registry(|registry| {
            registry
                .targets()
                .pane_target(pane, SessionChoice::MostRecent)
        })
        .unwrap_or(ResolvedTarget::EMPTY)
}

/// Prepares sampled notice data, then dispatches it without retaining a store borrow.
///
/// # Panics
/// The notice's model keys must still resolve while payload pins are acquired.
fn fire_notice(server: ServerBorrow<'_>, notice: InputNotice) {
    let mux = server.mux();
    let prepared = match notice {
        InputNotice::TitleChanged {
            pane,
            title,
        } => {
            let target = target_from_pane(server, pane);
            prepare_input_title_changed(mux, pane, target, &title)
        }
        InputNotice::Command {
            kind,
            facts,
            now,
        } => {
            let target = target_from_pane(server, facts.pane);
            prepare_input_command(mux, kind, facts, target, || now)
        }
        InputNotice::ShellPrompt(pane) => prepare_input_shell_prompt(mux, pane),
        InputNotice::Bell(pane) => prepare_input_bell(mux, pane),
        InputNotice::SetClipboard(pane) => prepare_input_set_clipboard(mux, pane),
        InputNotice::Activity(pane) => prepare_input_activity(mux, pane),
        InputNotice::PasteBufferChanged(name) => {
            let mut payload = NotificationData::new();
            payload.set(b"paste_buffer", &name);
            Notification::PasteBufferChanged(payload)
        }
        InputNotice::PasteBufferDeleted(name) => {
            let mut payload = NotificationData::new();
            payload.set(b"paste_buffer", &name);
            Notification::PasteBufferDeleted(payload)
        }
    };
    event_dispatch::fire(server, prepared);
}

/// Applies the model/option tail of `input_exit_rename()` before its border and status invalidations.
///
/// # Panics
/// The named window and its inherited automatic-rename option must remain registered.
fn rename(server: ServerBorrow<'_>, window: WindowKey, name: &[u8]) {
    let mux = server.mux();
    // Step 1: restore inheritance for an empty name, or install the explicit-name override.
    if name.is_empty() {
        mux.with_registry_mut(|registry| {
            let options = registry
                .window_mut(window)
                .expect("rename window is registered")
                .options_mut();
            if options
                .get_only(b"automatic-rename")
                .is_some()
            {
                // Removing a whole option cannot fail.
                let _ = options.unset(b"automatic-rename", None, None);
            }
        });
        // The option-store borrow must end before inheritance reborrows this window.
        if server
            .formats()
            .options(OptionOwner::Window(window))
            .number(b"automatic-rename")
            == 0
        {
            window_name::set_window_name(server, window, b"", true);
        }
    } else {
        mux.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window)
                .expect("rename window is registered");
            window
                .options_mut()
                .set_number(b"automatic-rename", 0);
        });
        window_name::set_window_name(server, window, name, true);
    }
    // Step 2: rename notification delivery finishes before borders and status are damaged.
    invalidate(server, Invalidation::WindowBorders(window));
    invalidate(server, Invalidation::StatusWindow(window));
}

/// Delegates presentation damage to the existing server/client selection rules.
pub(super) fn invalidate(server: ServerBorrow<'_>, invalidation: Invalidation) {
    let actions = ServerActions::new(server);
    match invalidation {
        Invalidation::WindowBorders(window) => actions.redraw_window_borders(window),
        Invalidation::StatusWindow(window) => actions.status_window(window),
        Invalidation::StatusSession(session) => actions.status_session(session),
        Invalidation::Window {
            window,
            flags,
        } => actions.refresh_window(window, flags),
    }
}

#[cfg(test)]
mod tests {
    use soma_events::event_registry::SinkKind;
    use soma_events::events::Events;

    use crate::event_dispatch;
    use crate::event_dispatch::SinkExecutor;
    use crate::test_fixtures::{self as S, PaneFixture};

    /// C input.c:796,3316,3325 keeps title A/B and intervening command notices ordered across one input batch.
    #[test]
    fn title_and_command_notices_keep_their_cross_family_batch_order() {
        use soma_runtime::runtime_startup;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            S::record_notification,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let fixture = PaneFixture::with_sinks(0, &SINKS);
        let server = fixture
            .fixture()
            .borrow();
        for event in [b"pane-title-changed".as_slice(), b"pane-command-started", b"pane-command-finished"] {
            Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .add_sink(event, SinkKind::HookEvent);
        }

        fixture.parse(b"\x1b]2;A\x07\x1b]133;C\x07\x1b]2;B\x07\x1b]133;D;3\x07");

        let seen: Vec<_> = S::observations(server)
            .into_iter()
            .map(|mut values| {
                (
                    values
                        .remove(b"event".as_slice())
                        .unwrap(),
                    values
                        .remove(b"new_title".as_slice())
                        .unwrap_or_default(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (b"pane-title-changed".to_vec(), b"A".to_vec()),
                (b"pane-command-started".to_vec(), Vec::new()),
                (b"pane-title-changed".to_vec(), b"B".to_vec()),
                (b"pane-command-finished".to_vec(), Vec::new()),
            ]
        );
    }
}

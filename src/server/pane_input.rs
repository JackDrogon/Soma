use super::ServerBorrow;
use crate::deadline::{DeadlineKind, DeadlineOwner};
use crate::emulator::input::{Suspend, input_parse_buffer};
use crate::emulator::input_effects::{InputEffect, InputEffects};
use crate::emulator::input_notifications::InputNotice;
use crate::emulator::pane_facts::PaneFacts;
use crate::kernel::model_key::PaneKey;
use crate::mux::window::Panes;
use crate::server::ServerActions;
use crate::server::input_effects;
use crate::server::layout_fix::fix_panes;

/// Parses new endpoint ingress after pipe/control forwarding, then restores and advances the buffer.
/// This is the server use case corresponding to `input_parse_pane()`; no store borrow crosses parsing.
///
/// # Panics
/// Panics if output timing precedes the epoch or a live input pane lacks required model/parser state.
pub(crate) fn parse_input(server: ServerBorrow<'_>, pane: PaneKey) {
    // Step 1: record output time and take the unread batch before activity delivery.
    let panes = Panes::new(server.mux());
    let (ingress, consumed) = panes.take_input(pane);
    let length = ingress.len() - consumed;
    // Step 2: share the same parse/effect boundary as command-supplied pane input.
    parse_buffer(server, pane, &ingress[consumed..]);
    // Step 3: recheck storage before restoring ingress; notification delivery may retire the pane.
    panes.restore_input(pane, ingress, length);
}

/// Commits activity, delivers its initial notice, then parses and executes the batch's ordered effects.
/// Empty batches do nothing. Model facts are sampled after activity reentry and before parser acquisition.
///
/// # Panics
/// Panics if the input pane/process/window or its parser registration is missing at its required step.
pub fn parse_buffer(server: ServerBorrow<'_>, pane: PaneKey, bytes: &[u8]) {
    let mux = server.mux();
    let formats = server.formats();
    if bytes.is_empty() {
        return;
    }
    // Step 1: activity is observable before parsing, including the pre-parse screen cursor.
    let mut effects = InputEffects::new();
    let mode = formats
        .pane_mode_facts(pane)
        .expect("input pane is registered");
    let (id, notify) = Panes::new(mux).commit_input_activity(pane, mode.active);
    if notify {
        effects.push(InputEffect::Notice(InputNotice::Activity(pane)));
        input_effects::flush(server, &mut effects);
    }
    // Step 2: activity callbacks have returned; sample the surviving pane's stable model facts.
    let facts = server
        .ui()
        .pane_facts(pane);
    let Some(mut facts) = facts else { return };
    let mut remaining = bytes;
    loop {
        let (consumed, suspend) =
            server.with_input(None, |input| input_parse_buffer(input, pane, id, remaining, facts, &mut effects));
        remaining = &remaining[consumed..];
        match suspend {
            Some(Suspend::AlternateScreen {
                on,
            }) => facts = repair_alternate_screen(server, pane, on),
            None => break,
        }
    }
    // Step 3: the writer and parser lease have returned before any effect can re-enter the stores.
    input_effects::flush(server, &mut effects);
}

/// Completes screen_write_alternateon/off's layout work before later mode parameters or input bytes.
/// No parser, model or screen borrow crosses layout repair or resize delivery.
fn repair_alternate_screen(server: ServerBorrow<'_>, key: PaneKey, on: bool) -> PaneFacts {
    let facts = if on {
        prepare_alternate_on(server, key)
    } else {
        repair_alternate_off(server, key)
    };
    ServerActions::new(server).redraw_window_borders(facts.window);
    facts
}

/// Clears preexisting resizes before layout repair, then delivers the final size exactly once if needed.
fn prepare_alternate_on(server: ServerBorrow<'_>, key: PaneKey) -> PaneFacts {
    let mux = server.mux();
    let (window, pending_resize) = mux.with_registry_and_pane_process_mut(|registry, processes| {
        let pane = registry
            .pane_mut(key)
            .expect("writer pane is registered");
        let pending = if let Some(record) = processes.get_mut(key) {
            let io = record.io_mut();
            let pending = io.has_pending_resizes();
            io.clear_pending_resizes();
            pending
        } else {
            false
        };
        (
            pane.window_key()
                .expect("writer pane window key"),
            pending,
        )
    });
    mux.deadlines()
        .disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneResize);
    fix_panes(server, window, None);
    mux.with_registry_and_pane_process(|registry, processes| {
        let pane = registry
            .pane(key)
            .expect("writer pane is registered");
        let Some(record) = processes.get(key) else { return };
        let io = record.io();
        if pending_resize || io.has_pending_resizes() {
            let window = registry
                .window_storage(window)
                .expect("writer window is registered");
            io.send_resize(
                pane.id()
                    .get(),
                pane.size(),
                window.pixels(),
            );
        }
    });
    mux.with_pane_process_mut(key, |record| {
        record
            .io_mut()
            .clear_pending_resizes();
    });
    server
        .ui()
        .pane_facts(key)
        .expect("writer pane is registered")
}

/// Restores pane geometry after the base screen has returned to its slot.
fn repair_alternate_off(server: ServerBorrow<'_>, key: PaneKey) -> PaneFacts {
    let window = server
        .mux()
        .with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("writer pane is registered");
            pane.window_key()
                .expect("writer pane window key")
        });
    fix_panes(server, window, None);
    server
        .ui()
        .pane_facts(key)
        .expect("writer pane is registered")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::screen::ScreenMode;
    use crate::emulator::test_support::input::PaneFixture;

    /// The CSI final byte is consumed once; an alias and SYNC remain pending even with no trailing bytes.
    #[test]
    fn alternate_suspension_resumes_modes_before_remaining_bytes() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        for tail in [b"".as_slice(), b"X"] {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let mux = core.mux_borrow();
            let server = core.server_borrow();
            let facts = core
                .ui_borrow()
                .pane_facts(pane)
                .unwrap();
            let sequence = b"\x1b[?1049;47;2026h";
            let bytes = [sequence.as_slice(), tail].concat();
            let mut effects = InputEffects::new();

            let (consumed, suspend) = server.with_input(None, |input| {
                input_parse_buffer(input, pane, facts.id, &bytes, facts, &mut effects)
            });
            assert_eq!(consumed, sequence.len());
            assert_eq!(
                suspend,
                Some(Suspend::AlternateScreen {
                    on: true
                })
            );
            mux.screens()
                .with_pane(pane, |screens| {
                    assert!(
                        screens
                            .base()
                            .saved_grid()
                            .is_some()
                    );
                    assert!(
                        !screens
                            .base()
                            .mode()
                            .contains(ScreenMode::SYNC)
                    );
                })
                .unwrap();

            let facts = repair_alternate_screen(server, pane, true);
            let (resumed, suspend) = server.with_input(None, |input| {
                input_parse_buffer(input, pane, facts.id, &bytes[consumed..], facts, &mut effects)
            });
            assert_eq!(resumed, tail.len());
            assert_eq!(suspend, None, "already-enabled alternate alias suspended again");
            mux.screens()
                .with_pane(pane, |screens| {
                    assert!(
                        screens
                            .base()
                            .mode()
                            .contains(ScreenMode::SYNC)
                    );
                    assert_eq!(
                        screens
                            .base()
                            .cursor_x(),
                        tail.len() as u32
                    );
                })
                .unwrap();
            input_effects::flush(server, &mut effects);
        }
    }
}

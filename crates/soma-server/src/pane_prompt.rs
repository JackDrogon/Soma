use soma_events::payload::window_notifications::{PanePromptNotification, pane_prompt_notification};
use soma_kernel::model_key::PaneKey;
use soma_mux::window::flags::PaneFlags;
use soma_ui::prompt::prompt_kind::PromptKind;

use super::server_borrow::ServerBorrow;
use crate::event_dispatch;

/// Port of `window_pane_clear_prompt()`: removes ownership, runs cleanup, then marks redraw and emits closed.
/// Missing panes/prompts are ignored. Cleanup runs outside owner borrows and may install a replacement;
/// notification is suppressed if the pane disappears or is destroyed during cleanup.
pub fn clear_prompt(server: ServerBorrow<'_>, key: PaneKey) {
    let clients = server.clients();
    // Step 1: take the old owner before callbacks can reenter the pane UI store.
    let input = server
        .ui()
        .prompt();
    let prompt = {
        let mut panes = input
            .panes()
            .records()
            .borrow_mut();
        panes
            .get_mut(key)
            .and_then(|ui| ui.take_prompt())
    };
    let Some((prompt, data)) = prompt else { return };
    let kind = match data {
        Some(data) => data.kind(),
        None => PromptKind::PROMPT_TYPE_INVALID,
    };
    // Step 2: finish cleanup outside owner borrows, then mark redraw even for a destroyed pane.
    prompt
        .free()
        .release(clients.queue(), clients.pins(), input.panes());
    let notify = {
        input
            .mux()
            .assert_registry_unborrowed();
        let mut registry = input
            .mux()
            .registry()
            .borrow_mut();
        registry
            .pane_mut(key)
            .map(|pane| {
                input
                    .formats()
                    .pane_screens()
                    .mark_redraw(pane.model_key());
                !pane
                    .flags()
                    .contains(PaneFlags::DESTROYED)
            })
    };
    // Step 3: publish the old kind only while the pane remains alive.
    if notify == Some(true) {
        let notification = pane_prompt_notification(
            server.mux(),
            PanePromptNotification::Closed,
            key,
            kind.name()
                .as_bytes(),
        );
        event_dispatch::fire(server, notification);
    }
}

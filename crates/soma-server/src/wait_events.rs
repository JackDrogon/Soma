use soma_events::payload::notification::Notification;
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::syntax::format_true;
use soma_kernel::error::bytes::build_bytes;
use soma_kernel::queue_item::QueueItemId;
use soma_text::c_string::c_string_bytes;

use super::server_borrow::ServerBorrow;

/// Executes one event waiter at its dispatch point, preserving `cmd_wait_for_event_cb()` ordering.
pub(crate) fn handle(server: ServerBorrow<'_>, notification: &Notification, item: QueueItemId) {
    let clients = server.clients();
    let waits = server
        .wait()
        .records();
    // Step 1: ignore a registration already removed by an earlier or nested sink.
    let Some((verbose, filter)) = waits
        .borrow_mut()
        .event_waiter_options(item)
    else {
        return;
    };

    // Step 2: print each field before reading the next; output may synchronously enter view mode.
    if verbose {
        for field in notification
            .data()
            .public_fields()
        {
            let value = field.render(
                server
                    .control()
                    .events(),
            );
            let line = build_bytes(|message| {
                message.bytes(field.name());
                message.bytes(b"=");
                message.bytes(&value);
            });
            let client = clients
                .queue()
                .with_item(item, |item| item.client());
            super::client_print::print_client(server, client, true, c_string_bytes(&line));
        }
    }

    // Step 3: expand against the post-output state without starting format jobs.
    if let Some(filter) = filter {
        let client = clients
            .queue()
            .with_item(item, |item| item.client());
        let mut tree = FormatTree::new_for_keys(
            server.formats(),
            FormatContext::Jobs,
            client,
            item,
            FormatTag::None,
            FormatFlags::NO_JOBS,
        );
        notification
            .data()
            .add_formats(
                server
                    .control()
                    .events(),
                &mut tree,
                b"",
            );
        if !format_true(&tree.expand(&filter)) {
            return;
        }
    }

    // Step 4: detach the waiter, continue its item, then remove its sink.
    super::wait_release::wake_event_waiter(server, item);
}

use soma_client::client_state::ClientState;
use soma_events::monitor::monitor_ref::MonitorChange;
use soma_mux::mux_state::MuxState;

use super::control_replies::ControlReplies;

/// Emits `%subscription-changed name $session @window index %pane : value`
/// for a monitor change. Unknown window/index/pane fields are `-`; names and
/// values retain raw bytes. Missing client/session storage suppresses the line.
/// Port of `control_sub_change()`; guard deferral keeps it outside command output.
pub fn control_sub_change(
    mux: &MuxState,
    clients: &ClientState,
    store: &super::control_store::ControlStore,
    change: &MonitorChange,
) {
    let target = {
        mux.assert_registry_unborrowed();
        clients.assert_registry_unborrowed();
        let models = mux
            .registry()
            .borrow();
        let clients = clients
            .registry()
            .borrow();
        let target = (|| {
            let client = change.client_key()?;
            clients.client(client)?;
            let session = models.session(change.session_key()?)?;
            let target = match change
                .winlink_key()
                .and_then(|key| models.winlink(key))
            {
                Some(winlink) => {
                    let window = models.window_storage(winlink.window_key()?)?;
                    let pane = change
                        .pane_key()
                        .and_then(|key| models.pane(key))
                        .map(|pane| pane.id());
                    Some((window.id(), winlink.index(), pane))
                }
                None => None,
            };
            Some((client, session.id(), target))
        })();
        // Notification output needs an exclusive client borrow after both reads end.
        drop(clients);
        drop(models);
        target
    };
    let Some((client, session_id, target)) = target else {
        return;
    };
    ControlReplies::new(clients, store, client).notify_fmt(|line| {
        line.bytes(b"%subscription-changed ");
        line.bytes(change.name());
        write!(line, " {session_id} ");
        // The target is reported as far as it is known; the unknown parts of a
        // window/pane triple are held open with "-".
        match target {
            Some((window, index, Some(pane))) => write!(line, "{window} {index} {pane}"),
            Some((window, index, None)) => write!(line, "{window} {index} -"),
            None => {
                line.bytes(b"- - -");
            }
        }
        line.bytes(b" : ");
        line.bytes(change.value());
    });
}

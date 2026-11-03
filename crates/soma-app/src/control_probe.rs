//! Resource-probe requests that arrive as control input lines.
//!
//! The input task reads them, but only the driver owns everything a census walks, so the task hands each
//! request over and the driver answers it in the same turn, before queued commands run. Ordinary builds
//! never claim a line.

#[cfg(soma_internal_resource_probe)]
use std::cell::RefCell;
#[cfg(soma_internal_resource_probe)]
use std::mem;

#[cfg(soma_internal_resource_probe)]
use soma_control::control_clients::ControlClients;
use soma_id::model_key::ClientKey;
use soma_resource::handle::Ref;
use soma_resource::kind::Fd;
#[cfg(soma_internal_resource_probe)]
use soma_resource_probe::census::native_resource_snapshot::NativeResourceSnapshot;
#[cfg(soma_internal_resource_probe)]
use soma_resource_probe::recorder::imp;

use crate::core::CoreState;

/// Probe lines waiting for the driver, in arrival order.
#[derive(Default)]
pub(crate) struct ControlProbes {
    #[cfg(soma_internal_resource_probe)]
    pending: RefCell<Vec<(ClientKey, Ref<Fd>, Vec<u8>)>>,
}

#[cfg(soma_internal_resource_probe)]
impl ControlProbes {
    /// Takes a probe request from `client`'s input instead of the command queue.
    pub(crate) fn claim(&self, client: ClientKey, input: Ref<Fd>, line: &[u8]) -> bool {
        if !imp::is_request(line) {
            return false;
        }
        self.pending
            .borrow_mut()
            .push((client, input, line.to_vec()));
        true
    }

    /// Answers each claimed request with a census the driver collects, replying to clients still in control
    /// mode. A snapshot first releases the reader's consumed input storage so the report does not count it.
    pub(crate) fn answer(&self, core: &CoreState, mut snapshot: impl FnMut() -> NativeResourceSnapshot) {
        let pending = mem::take(
            &mut *self
                .pending
                .borrow_mut(),
        );
        for (client, input, line) in pending {
            let input = core
                .mux_borrow()
                .streams()
                .io()
                .port(input);
            let Some(response) = imp::answer_request(&line, || input.release_consumed_input(), &mut snapshot)
            else {
                continue;
            };
            assert!(!response.contains('\0'), "internal resource probe response contains NUL");
            let control = core.control_borrow();
            if !control
                .store()
                .contains(client)
            {
                continue;
            }
            ControlClients::new(control)
                .context(client)
                .write_fmt(|line| line.bytes(response.as_bytes()));
        }
    }
}

#[cfg(not(soma_internal_resource_probe))]
impl ControlProbes {
    /// Ordinary builds pass every line to the command queue.
    pub(crate) fn claim(&self, _client: ClientKey, _input: Ref<Fd>, _line: &[u8]) -> bool {
        false
    }

    /// Ordinary builds have no requests to answer.
    pub(crate) fn answer(&self, _core: &CoreState, _snapshot: impl FnMut()) {}
}

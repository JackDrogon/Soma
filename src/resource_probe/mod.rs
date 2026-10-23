//! The internal resource probe: Soma's own diagnostic recorder for control, pane-pipe and shutdown scenarios.
//! Probe builds (`--cfg soma_internal_resource_probe`) record; ordinary builds compile an empty twin.

mod recorder;

pub use recorder::{
    ControlDecisionReason, answer_request, measure, observe_control_decision, observe_control_queue,
    observe_pane_maintenance, observe_pipe_before_drop, observe_pipe_enqueue, observe_pipe_queue,
    record_shutdown_completed, record_shutdown_phase,
};

#[cfg(test)]
pub(crate) mod test_support;

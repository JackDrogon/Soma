use crate::app::core::CoreState;
use crate::app::server_client::ClientFlags;
use crate::mux::PaneId;
use crate::mux::model::{ClientKey, PaneKey};
use crate::mux::window::PaneBufferOffset;
use crate::runtime::probe::{self, ControlDecisionReason};

use super::output::CONTROL_BUFFER_LOW;
use super::reply::ControlReplies;
use super::state::{ControlPaneFlags, ControlState, PaneReadState};

/// Tracked pane cursors and explicit pause/off transitions for one control client.
#[derive(Clone, Copy)]
pub(super) struct ControlPaneOutput<'a> {
    core: &'a CoreState,
    client: ClientKey,
}

impl<'a> ControlPaneOutput<'a> {
    /// Borrows pane-output state without extending the client's lifetime.
    pub(super) fn new(core: &'a CoreState, client: ClientKey) -> Self {
        Self {
            core,
            client,
        }
    }

    fn update_pane<R>(
        &self,
        pane: PaneKey,
        update: impl FnOnce(&mut ControlState, PaneId, PaneBufferOffset) -> R,
    ) -> Option<R> {
        self.core
            .with_registry_mut(|registry| {
                let pane = registry.pane(pane)?;
                let pane_id = pane.id();
                let offset = *pane.output_offset();
                let state = registry
                    .client_mut(self.client)?
                    .control_state_mut()?;
                Some(update(state, pane_id, offset))
            })
    }

    /// Enables output for a pane already tracked by this control client.
    pub(super) fn set_pane_on(&self, pane: PaneKey) {
        let _ = self.update_pane(pane, |state, pane_id, offset| {
            let Some(control_pane) = state.pane_mut(pane_id) else {
                return;
            };
            control_pane.resume(ControlPaneFlags::OFF, offset);
        });
    }

    /// Disables output for a pane and discards its queued output.
    pub(super) fn set_pane_off(&self, pane: PaneKey) {
        let _ = self.update_pane(pane, |state, pane_id, offset| {
            state.ensure_pane(pane_id, offset);
            state.discard_pane_output(pane_id);
            let control_pane = state
                .pane_mut(pane_id)
                .expect("the control pane was just ensured");
            control_pane.turn_off(offset);
        });
    }

    /// Resumes an explicitly paused pane and reports the transition.
    pub(super) fn continue_pane(&self, pane: PaneKey) {
        let resumed = self
            .update_pane(pane, |state, pane_id, offset| {
                let control_pane = state.pane_mut(pane_id)?;
                if !control_pane.resume(ControlPaneFlags::PAUSED, offset) {
                    return None;
                }
                Some(pane_id)
            })
            .flatten();
        let Some(pane_id) = resumed else { return };
        ControlReplies::new(self.core, self.client).notify_fmt(|line| write!(line, "%continue {pane_id}"));
    }

    /// Pauses a pane, discards its queued output and reports the transition.
    pub(super) fn pause_pane(&self, pane: PaneKey) {
        let paused = self
            .update_pane(pane, |state, pane_id, offset| {
                let control_pane = state.ensure_pane(pane_id, offset);
                if !control_pane.pause() {
                    return None;
                }
                state.discard_pane_output(pane_id);
                Some(pane_id)
            })
            .flatten();
        let Some(pane_id) = paused else { return };
        ControlReplies::new(self.core, self.client).notify_fmt(|line| write!(line, "%pause {pane_id}"));
    }

    /// Resets a tracked pane to the pane buffer's current read position.
    pub(super) fn reset_pane(&self, pane: PaneKey) {
        let _ = self.update_pane(pane, |state, pane_id, offset| {
            if state
                .pane(pane_id)
                .is_none()
            {
                return;
            }
            state.discard_pane_output(pane_id);
            let control_pane = state
                .pane_mut(pane_id)
                .expect("the control pane was checked above");
            control_pane.reset_offset(offset);
        });
    }

    /// Snapshots one pane's control read cursor without exposing state-owned storage.
    pub(super) fn pane_offset(&self, pane: PaneId) -> PaneReadState {
        let Some((no_output, has_state, pane_state, client_pid, queue_bytes)) = self
            .core
            .with_registry(|registry| {
                let client = registry.client(self.client)?;
                let state = client.control_state();
                let queue_bytes = state.map_or(0, ControlState::write_queue_bytes);
                let pane_state = state
                    .and_then(|state| state.pane(pane))
                    .map(|pane| (pane.offset(), pane.flags()));
                Some((
                    client
                        .flags()
                        .intersects(ClientFlags::CONTROL_NO_OUTPUT),
                    state.is_some(),
                    pane_state,
                    client
                        .pid()
                        .as_raw(),
                    queue_bytes,
                ))
            })
        else {
            return PaneReadState::default();
        };

        let observe = |blocked, reason| {
            probe::observe_control_decision(pane.get(), client_pid, queue_bytes, blocked, reason)
        };
        if no_output {
            observe(false, ControlDecisionReason::NoOutput);
            return PaneReadState::default();
        }
        if !has_state {
            return PaneReadState::default();
        }
        let Some((offset, flags)) = pane_state else {
            observe(false, ControlDecisionReason::MissingPane);
            return PaneReadState::default();
        };
        if flags.contains(ControlPaneFlags::PAUSED) {
            observe(false, ControlDecisionReason::Paused);
            return PaneReadState::default();
        }
        if flags.contains(ControlPaneFlags::OFF) {
            observe(true, ControlDecisionReason::PaneOff);
            return PaneReadState {
                offset: None,
                blocked: true,
            };
        }

        let queue_blocked = queue_bytes >= CONTROL_BUFFER_LOW;
        let reason = if queue_blocked {
            ControlDecisionReason::QueueThreshold
        } else {
            ControlDecisionReason::QueueBelowThreshold
        };
        observe(queue_blocked, reason);
        PaneReadState {
            offset: Some(offset),
            blocked: queue_blocked,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::window::Pane;

    mod cursor_transitions {
        use super::*;

        /// Given a paused pane whose output advances, when continued, then the cursor catches up only once.
        #[test]
        fn continuing_copies_the_live_cursor_and_notifies_once() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = crate::control::test_support::queued_client(&core);
            let pane_id = PaneId::new(7);
            let key = core.with_registry_mut(|registry| {
                let mut pane = Box::new(Pane::empty());
                pane.output_offset_mut()
                    .used = 10;
                let key = registry.insert_pane(pane);
                registry
                    .pane_mut(key)
                    .unwrap()
                    .bind(pane_id, key);
                key
            });
            let output = ControlPaneOutput::new(&core, client);
            output.pause_pane(key);
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(key)
                    .unwrap()
                    .output_offset_mut()
                    .used = 24
            });

            // When
            output.continue_pane(key);
            output.continue_pane(key);

            // Then
            let cursor = output.pane_offset(pane_id);
            assert_eq!(
                cursor
                    .offset
                    .unwrap()
                    .used,
                24,
                "continued cursor"
            );
            assert!(!cursor.blocked, "continued pane is still blocked");
            assert_eq!(
                crate::control::test_support::replies(&core, client),
                [b"%pause %7".to_vec(), b"%continue %7".to_vec()],
                "transition notifications"
            );
        }
    }
}

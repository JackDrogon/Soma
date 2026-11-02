use soma_turn::scheduler::Phase;

/// Home phase of pane stream pumps and sessions.
pub(crate) const ENDPOINT: Phase = Phase::new(0);

/// Other phases are introduced with their resource migrations.
pub(crate) const PHASE_COUNT: usize = 1;

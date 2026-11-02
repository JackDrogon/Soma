//! The emulator's timers (tmux's input parser `timer` and `input_request` timers, and the synchronized-output timer of
//! `screen-write.c`), kept in the emulator's own table.

use std::num::NonZeroU64;

use soma_id::model_key::PaneKey;
use soma_timer::deadlines::{DueDeadline, TimerKind};
use soma_timer::timer_table::{TimerTable, Timers};

/// Nonzero identity of a registered input parser; parsers are looked up and timed by it.
/// Retaining the identity does not keep the parser alive or cancel its timers.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(transparent)]
pub struct InputDeadlineOwner(NonZeroU64);

impl InputDeadlineOwner {
    /// Validates a registration number, rejecting the zero sentinel.
    pub const fn new(value: u64) -> Option<Self> {
        match NonZeroU64::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }
}

/// The two timers every input parser has.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ParserTimer {
    /// Abandons an input sequence that has not returned to the ground state in time.
    Ground,
    /// Expires unanswered terminal queries and releases replies queued behind them.
    Request,
}

/// One of the emulator's timers.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum EmulatorTimer {
    /// A parser timer, owned by that parser.
    Parser(ParserTimer),
    /// Flushes pane drawing held by an unfinished synchronized-output sequence, owned by the pane.
    SynchronizedOutput,
}

/// What an emulator timer belongs to.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum EmulatorTimerOwner {
    /// A registered input parser.
    Parser(InputDeadlineOwner),
    /// A pane whose screen holds synchronized output.
    Pane(PaneKey),
}

impl TimerKind for EmulatorTimer {
    type Owner = EmulatorTimerOwner;

    /// Parser timers belong to parsers and the synchronized-output timer to panes.
    fn belongs_to(self, owner: EmulatorTimerOwner) -> bool {
        matches!(
            (self, owner),
            (Self::Parser(_), EmulatorTimerOwner::Parser(_))
                | (Self::SynchronizedOutput, EmulatorTimerOwner::Pane(_))
        )
    }
}

/// The emulator's timer records.
pub type EmulatorTimerTable = TimerTable<EmulatorTimer>;
/// The emulator's timer table paired with the role's rank issuer.
pub type EmulatorTimers<'a> = Timers<'a, EmulatorTimer>;
/// A due emulator timer.
pub type EmulatorDue = DueDeadline<EmulatorTimer>;

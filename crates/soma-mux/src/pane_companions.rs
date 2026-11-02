//! A pane's process and stream records viewed as a pair, for callers that still borrow them together with the
//! model. The two tables stay separate; a pair exists only while both records are registered under the key.

use soma_id::model_key::PaneKey;
use soma_pane_io::pane_io::PaneIo;
use soma_pane_io::pane_streams::PaneStreams;
use soma_pane_process::pane_process::PaneProcess;
use soma_pane_process::pane_processes::PaneProcesses;
use soma_slots::companion_slots::CompanionError;

/// Shared view of both companion tables.
#[derive(Clone, Copy)]
pub struct PaneCompanions<'a> {
    processes: &'a PaneProcesses,
    streams: &'a PaneStreams,
}

/// One pane's process and stream records, borrowed together.
#[derive(Clone, Copy)]
pub struct PaneCompanion<'a> {
    process: &'a PaneProcess,
    io: &'a PaneIo,
}

/// Exclusive view of both companion tables.
pub struct PaneCompanionsMut<'a> {
    processes: &'a mut PaneProcesses,
    streams: &'a mut PaneStreams,
}

/// One pane's process and stream records, borrowed exclusively together.
pub struct PaneCompanionMut<'a> {
    process: &'a mut PaneProcess,
    io: &'a mut PaneIo,
}

impl<'a> PaneCompanions<'a> {
    /// Pairs the two tables without borrowing either cell.
    pub fn new(processes: &'a PaneProcesses, streams: &'a PaneStreams) -> Self {
        Self {
            processes,
            streams,
        }
    }

    /// The process table alone.
    pub fn processes(&self) -> &'a PaneProcesses {
        self.processes
    }

    /// The stream table alone.
    pub fn streams(&self) -> &'a PaneStreams {
        self.streams
    }

    /// The key's records when both are registered.
    pub fn get(&self, key: PaneKey) -> Option<PaneCompanion<'a>> {
        Some(PaneCompanion {
            process: self
                .processes
                .get(key)?,
            io: self
                .streams
                .get(key)?,
        })
    }
}

impl<'a> PaneCompanion<'a> {
    /// Pairs records the caller already holds, such as empty defaults for an unregistered pane.
    pub fn new(process: &'a PaneProcess, io: &'a PaneIo) -> Self {
        Self {
            process,
            io,
        }
    }

    /// The program running behind the pane.
    pub fn process(&self) -> &'a PaneProcess {
        self.process
    }

    /// The pane's byte streams.
    pub fn io(&self) -> &'a PaneIo {
        self.io
    }
}

impl<'a> PaneCompanionsMut<'a> {
    /// Pairs the two tables without borrowing either cell.
    pub fn new(processes: &'a mut PaneProcesses, streams: &'a mut PaneStreams) -> Self {
        Self {
            processes,
            streams,
        }
    }

    /// Shared view of the same tables for read-only helpers.
    pub fn shared(&self) -> PaneCompanions<'_> {
        PaneCompanions::new(self.processes, self.streams)
    }

    /// The key's records when both are registered.
    pub fn get(&self, key: PaneKey) -> Option<PaneCompanion<'_>> {
        self.shared()
            .get(key)
    }

    /// The key's records, exclusively, when both are registered.
    pub fn get_mut(&mut self, key: PaneKey) -> Option<PaneCompanionMut<'_>> {
        Some(PaneCompanionMut {
            process: self
                .processes
                .get_mut(key)?,
            io: self
                .streams
                .get_mut(key)?,
        })
    }

    /// The process table alone.
    pub fn processes(&self) -> &PaneProcesses {
        self.processes
    }

    /// The process table alone, exclusively.
    pub fn processes_mut(&mut self) -> &mut PaneProcesses {
        self.processes
    }

    /// The stream table alone.
    pub fn streams(&self) -> &PaneStreams {
        self.streams
    }

    /// The stream table alone, exclusively.
    pub fn streams_mut(&mut self) -> &mut PaneStreams {
        self.streams
    }

    /// Registers both records under a fresh key.
    ///
    /// # Errors
    /// The key's slot is occupied by another generation in either table; neither table changes.
    pub fn register(&mut self, key: PaneKey, process: PaneProcess, io: PaneIo) -> Result<(), CompanionError> {
        self.processes
            .register(key, process)?;
        if let Err(error) = self
            .streams
            .register(key, io)
        {
            self.processes
                .take(key);
            return Err(error);
        }
        Ok(())
    }

    /// Takes both records; the caller drops the process record before the streams' endpoints.
    pub fn take(&mut self, key: PaneKey) -> Option<(PaneProcess, PaneIo)> {
        let process = self
            .processes
            .take(key);
        let io = self
            .streams
            .take(key);
        Some((process?, io?))
    }
}

impl PaneCompanionMut<'_> {
    /// The program running behind the pane.
    pub fn process(&self) -> &PaneProcess {
        self.process
    }

    /// The program running behind the pane, exclusively.
    pub fn process_mut(&mut self) -> &mut PaneProcess {
        self.process
    }

    /// The pane's byte streams.
    pub fn io(&self) -> &PaneIo {
        self.io
    }

    /// The pane's byte streams, exclusively.
    pub fn io_mut(&mut self) -> &mut PaneIo {
        self.io
    }
}

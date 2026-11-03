//! The internal resource probe.
//!
//! Probe builds (`--cfg soma_internal_resource_probe`) compile the recording
//! implementation. Ordinary builds compile an empty twin with the same
//! signatures, so call sites need no cfg; inputs that cost something to read
//! are passed as closures, which the empty twin never calls.

/// Why a control client's pane read was allowed or held back.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlDecisionReason {
    /// The client suppresses all pane output, so it does not hold back pane reads.
    NoOutput,
    /// The client has no record of this pane and cannot hold back its reads.
    MissingPane,
    /// Output for this pane is paused for the client and does not hold back reads.
    Paused,
    /// The client's pane output is switched off and holds back further reads.
    PaneOff,
    /// Queued output has reached the threshold that holds back pane reads.
    QueueThreshold,
    /// Queued output is below the threshold, allowing pane reads to continue.
    QueueBelowThreshold,
}

impl ControlDecisionReason {
    /// Stable scalar label used in diagnostic control-decision records.
    #[cfg(soma_internal_resource_probe)]
    const fn name(self) -> &'static str {
        match self {
            Self::NoOutput => "nooutput",
            Self::MissingPane => "missing_pane",
            Self::Paused => "paused",
            Self::PaneOff => "pane_off",
            Self::QueueThreshold => "queue_threshold",
            Self::QueueBelowThreshold => "queue_below_threshold",
        }
    }
}

/// A queue depth that was never read.
#[cfg(not(soma_internal_resource_probe))]
#[derive(Clone, Copy, Debug)]
pub struct Measured;

/// Zero-cost ordinary-build implementations that never evaluate measurement closures.
#[cfg(not(soma_internal_resource_probe))]
pub mod imp {
    use super::{ControlDecisionReason, Measured};

    /// Produce an empty measurement without evaluating the supplied queue-reading closure.
    pub fn measure(_read: impl FnOnce() -> usize) -> Measured {
        Measured
    }

    /// No control line is a probe request in an ordinary build.
    pub fn is_request(_line: &[u8]) -> bool {
        false
    }

    /// Leave every control line to ordinary command handling; never invoke the ingress-release closure.
    pub fn answer_request<S>(
        _line: &[u8],
        _release_idle_ingress: impl FnOnce(),
        _collect_snapshot: impl FnOnce() -> S,
    ) -> Option<String> {
        None
    }

    /// Ordinary-build no-op; the post-operation queue-reading closure is not evaluated.
    pub fn observe_control_queue(
        _client_pid: i32,
        _stage: &'static str,
        _before: Measured,
        _after: impl FnOnce() -> usize,
    ) {
    }

    /// Ordinary-build no-op that neither records nor changes a control read decision.
    pub fn observe_control_decision(
        _pane: u32,
        _client_pid: i32,
        _queue: usize,
        _off: bool,
        _reason: ControlDecisionReason,
    ) {
    }

    /// Ordinary-build no-op; input/pipe queue closures are never evaluated.
    pub fn observe_pane_maintenance(
        _pane: u32,
        _attached_clients: u32,
        _off: bool,
        _queues: impl FnOnce() -> (usize, bool, usize),
    ) {
    }

    /// Ordinary-build no-op; queued-byte measurement is not read and no output is consumed.
    pub fn observe_pipe_enqueue(_pane: u32, _bytes: usize, _before: Measured, _after: impl FnOnce() -> usize) {}

    /// Ordinary-build no-op that never evaluates the optional pipe-queue measurement.
    pub fn observe_pipe_queue(_pane: u32, _stage: &'static str, _queue: impl FnOnce() -> Option<usize>) {}

    /// Ordinary-build no-op that never reads the queue at the owner's drop boundary.
    pub fn observe_pipe_before_drop(_pane: u32, _queue: impl FnOnce() -> usize) {}

    /// Ordinary-build no-op; it takes no census and does not affect shutdown ordering.
    pub fn record_shutdown_phase<S>(_phase: &str, _collect_snapshot: impl FnOnce() -> S) {}

    /// Ordinary-build no-op with no post-owner lifetime accounting.
    pub fn record_shutdown_completed<S>(_collect_snapshot: impl FnOnce() -> S) {}
}

/// Probe-build recording, request handling, and bounded resource observations.
#[cfg(soma_internal_resource_probe)]
pub mod imp {
    use std::cell::RefCell;
    use std::fs::{File, OpenOptions};
    use std::io::{self, BufWriter, Write};
    use std::path::PathBuf;
    use std::{env, fmt};

    use soma_runtime::census::native_resource_snapshot::NativeResourceSnapshot;

    use super::ControlDecisionReason;

    /// Pane public ID and client PID whose control-pressure evidence is selected for observation.
    /// These are labels only; the probe does not keep either owner alive.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    struct ControlTarget {
        pane: u32,
        client_pid: i32,
    }

    const TRACE_PATH_ENV: &str = "SOMA_INTERNAL_RESOURCE_PROBE_FILE";

    /// Accumulated queue/maintenance evidence for the selected control pane and client.
    /// The 512-byte low-water and 8192-byte refill observations describe existing domain policy,
    /// not hard queue limits. A pending decision applies only to the next maintenance observation.
    #[derive(Default)]
    struct ControlSummary {
        write_line_calls: u64,
        flush_all_blocks_calls: u64,
        write_data_calls: u64,
        max_queue: usize,
        saw_refill_8192: bool,
        saw_off_at_or_above_512: bool,
        saw_on_below_512_after_off: bool,
        target: Option<ControlTarget>,
        last_target_decision: Option<(usize, bool, ControlDecisionReason)>,
        pending_target_decision: Option<(usize, bool, ControlDecisionReason)>,
        last_target_maintenance: Option<bool>,
        threshold_off: Option<(usize, u32)>,
        recovery: Option<(usize, u32)>,
    }

    impl ControlSummary {
        /// Consumes exactly the immediately preceding decision, even when this maintenance is not selected.
        /// Threshold/recovery evidence requires the selected pane and one attached client; no owner is changed.
        fn observe_maintenance(&mut self, pane: u32, attached_clients: u32, off: bool) {
            // Step 1: spend the pending decision before filtering, so rejected observations cannot lend it onward.
            let decision = self
                .pending_target_decision
                .take();
            if self
                .target
                .map(|target| target.pane)
                != Some(pane)
                || attached_clients != 1
            {
                return;
            }
            let Some((queue, decision_off, reason)) = decision else {
                return;
            };

            // Step 2: latch the first threshold stop before accepting recovery evidence from a later observation.
            if off && decision_off && reason == ControlDecisionReason::QueueThreshold && queue >= 512 {
                self.threshold_off
                    .get_or_insert((queue, attached_clients));
                self.saw_off_at_or_above_512 = true;
            }
            if !off
                && !decision_off
                && reason == ControlDecisionReason::QueueBelowThreshold
                && queue < 512
                && self
                    .threshold_off
                    .is_some()
            {
                self.recovery
                    .get_or_insert((queue, attached_clients));
                self.saw_on_below_512_after_off = true;
            }
        }
    }

    /// Observed pipe backlog totals and the explicit before-drop boundary for a capture.
    /// Queue decreases estimate consumption; reaching zero alone is not evidence that the owner freed it.
    #[derive(Default)]
    struct PipeSummary {
        pane: Option<u32>,
        enqueued: u64,
        consumed: u64,
        max_queue: usize,
        current_queue: usize,
        maintenance_off: u64,
        before_free_queue: Option<usize>,
        last_maintenance_trace: Option<(u32, usize, bool)>,
    }

    /// Internal diagnostic request or trace-file failure, converted to a sanitized control response.
    /// Owned path/I/O errors retain details until formatting; these do not redefine product I/O policy.
    #[derive(Debug)]
    enum ProbeError {
        TracePathMissing,
        TraceOpen {
            path: PathBuf,
            source: io::Error,
        },
        TraceWrite(io::Error),
        TraceFlush(io::Error),
        NotArmed,
        NoScenario,
        ScenarioInvalid,
        ControlTargetMissing,
        SnapshotLabelInvalid,
        RequestInvalid,
        PanePrefixMissing,
        PaneInvalid,
        PositiveNumberInvalid(&'static str),
    }

    impl fmt::Display for ProbeError {
        /// Format the specific request or trace I/O failure before response sanitization.
        fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::TracePathMissing => write!(out, "missing {TRACE_PATH_ENV}"),
                Self::TraceOpen {
                    path,
                    source,
                } => write!(out, "open {}: {source}", path.display()),
                Self::TraceWrite(source) => write!(out, "write resource trace: {source}"),
                Self::TraceFlush(source) => write!(out, "flush resource trace: {source}"),
                Self::NotArmed => out.write_str("probe is not armed"),
                Self::NoScenario => out.write_str("probe has no active scenario"),
                Self::ScenarioInvalid => out.write_str("invalid scenario"),
                Self::ControlTargetMissing => out.write_str("control reset requires pane and client pid"),
                Self::SnapshotLabelInvalid => out.write_str("invalid snapshot label"),
                Self::RequestInvalid => out.write_str("invalid request"),
                Self::PanePrefixMissing => out.write_str("control pane must use %ID form"),
                Self::PaneInvalid => out.write_str("invalid control pane"),
                Self::PositiveNumberInvalid(label) => write!(out, "invalid {label}"),
            }
        }
    }

    /// Selected diagnostic capture scenario, reset explicitly by an internal control request.
    /// This labels recorded evidence and owns no pane, client, or transport resource.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Scenario {
        Lifecycle,
        Control,
        Pipe,
    }

    impl Scenario {
        /// Recognize one supported scenario label; unknown or nonmatching bytes return `None`.
        fn parse(value: &[u8]) -> Option<Self> {
            match value {
                b"lifecycle" => Some(Self::Lifecycle),
                b"control" => Some(Self::Control),
                b"pipe" => Some(Self::Pipe),
                _ => None,
            }
        }

        /// Stable scenario label shared by trace lines and request responses.
        const fn name(self) -> &'static str {
            match self {
                Self::Lifecycle => "lifecycle",
                Self::Control => "control",
                Self::Pipe => "pipe",
            }
        }
    }

    /// One bounded, scalar-only observation awaiting a report write, ordered by capture sequence.
    /// Queue values are byte lengths rather than ownership or physical write acknowledgements.
    #[derive(Clone, Copy, Debug)]
    enum TraceEvent {
        ControlQueue {
            seq: u64,
            client_pid: i32,
            stage: &'static str,
            before: usize,
            after: usize,
        },
        ControlDecision {
            seq: u64,
            pane: u32,
            client_pid: i32,
            queue: usize,
            off: bool,
            reason: ControlDecisionReason,
        },
        Maintenance {
            seq: u64,
            pane: u32,
            attached_clients: u32,
            input_queue: usize,
            pipe_present: bool,
            pipe_queue: usize,
            off: bool,
        },
        PipeQueue {
            seq: u64,
            stage: &'static str,
            pane: u32,
            bytes: usize,
            queue: usize,
        },
    }

    impl TraceEvent {
        /// Encode one observation with its selected scenario into the resource trace line format.
        /// Formatting does not read terminal payload or mutate the observed owners.
        fn line(self, scenario: Scenario) -> String {
            match self {
                Self::ControlQueue {
                    seq,
                    client_pid,
                    stage,
                    before,
                    after,
                } => format!(
                    "SOMA_RESOURCE_TRACE schema=1 scenario={} seq={seq} event=control_queue client_pid={client_pid} stage={stage} before={before} after={after}",
                    scenario.name(),
                ),
                Self::ControlDecision {
                    seq,
                    pane,
                    client_pid,
                    queue,
                    off,
                    reason,
                } => format!(
                    "SOMA_RESOURCE_TRACE schema=1 scenario={} seq={seq} event=control_decision pane={pane} client_pid={client_pid} queue={queue} off={} reason={}",
                    scenario.name(),
                    u8::from(off),
                    reason.name(),
                ),
                Self::Maintenance {
                    seq,
                    pane,
                    attached_clients,
                    input_queue,
                    pipe_present,
                    pipe_queue,
                    off,
                } => format!(
                    "SOMA_RESOURCE_TRACE schema=1 scenario={} seq={seq} event=maintenance pane={pane} attached_clients={attached_clients} input_queue={input_queue} pipe_present={} pipe_queue={pipe_queue} off={}",
                    scenario.name(),
                    u8::from(pipe_present),
                    u8::from(off),
                ),
                Self::PipeQueue {
                    seq,
                    stage,
                    pane,
                    bytes,
                    queue,
                } => format!(
                    "SOMA_RESOURCE_TRACE schema=1 scenario={} seq={seq} event=pipe_queue stage={stage} pane={pane} bytes={bytes} queue={queue}",
                    scenario.name(),
                ),
            }
        }
    }

    const REQUEST_PREFIX: &[u8] = b"__soma-resource-probe-v1";
    const SNAPSHOT_PREFIX: &[u8] = b"__soma-resource-probe-v1 snapshot ";
    const MAX_TRACE_EVENTS: usize = 16_384;

    /// Role-thread diagnostic state owning an optional trace writer and bounded pending observations.
    /// Explicit reset selects a scenario and restarts capture; report stops capture and drains events.
    /// No domain owner or resource lease is retained by these scalar summaries.
    struct ProbeState {
        writer: Option<BufWriter<File>>,
        scenario: Option<Scenario>,
        capture: bool,
        next_seq: u64,
        events: Vec<TraceEvent>,
        dropped_events: u64,
        control: ControlSummary,
        pipe: PipeSummary,
    }

    impl Default for ProbeState {
        /// Start disarmed with no active scenario, writer, or captured events.
        fn default() -> Self {
            Self {
                writer: None,
                scenario: None,
                capture: false,
                next_seq: 1,
                events: Vec::new(),
                dropped_events: 0,
                control: ControlSummary::default(),
                pipe: PipeSummary::default(),
            }
        }
    }

    impl ProbeState {
        /// Open and truncate the configured trace file on first arm, retaining a buffered writer.
        /// An existing writer is reused; absent path or open failure leaves this state disarmed.
        fn arm(&mut self) -> Result<(), ProbeError> {
            if self
                .writer
                .is_some()
            {
                return Ok(());
            }
            let path = env::var_os(TRACE_PATH_ENV)
                .map(PathBuf::from)
                .ok_or(ProbeError::TracePathMissing)?;
            let file = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(&path)
                .map_err(|source| ProbeError::TraceOpen {
                    path,
                    source,
                })?;
            self.writer = Some(BufWriter::new(file));
            Ok(())
        }

        /// Arm the writer, clear prior evidence, and emit a flushed scenario-reset record.
        /// Arm errors leave the previous state unchanged; a write/flush failure occurs after reset.
        fn reset(
            &mut self,
            scenario: Scenario,
            control_target: Option<ControlTarget>,
        ) -> Result<(), ProbeError> {
            self.arm()?;
            self.clear_scenario(scenario, control_target);
            self.write_line(&format!("SOMA_RESOURCE_REPORT schema=1 kind=reset scenario={}", scenario.name()))
        }

        /// Replace scenario selection, enable capture, and clear event/summary state without reopening the file.
        fn clear_scenario(&mut self, scenario: Scenario, control_target: Option<ControlTarget>) {
            self.scenario = Some(scenario);
            self.capture = true;
            self.next_seq = 1;
            self.events
                .clear();
            self.dropped_events = 0;
            self.control = ControlSummary::default();
            self.control
                .target = control_target;
            self.pipe = PipeSummary::default();
        }

        /// Capture a sequenced event only while enabled and below the fixed event-count limit.
        /// Disabled/full capture never evaluates the constructor; full capture counts the omitted event.
        fn push(&mut self, event: impl FnOnce(u64) -> TraceEvent) {
            if !self.capture {
                return;
            }
            if self
                .events
                .len()
                == MAX_TRACE_EVENTS
            {
                self.dropped_events += 1;
                return;
            }
            let seq = self.next_seq;
            self.next_seq += 1;
            self.events
                .push(event(seq));
        }

        /// Select the first observed pipe pane, then track only that pane's current/max byte backlog.
        /// A decrease adds to observed consumption without asserting a physical write or owner drop.
        fn observe_pipe_queue(&mut self, pane: u32, queue: usize) {
            if let Some(active_pane) = self
                .pipe
                .pane
            {
                if active_pane != pane {
                    return;
                }
            } else {
                self.pipe
                    .pane = Some(pane);
            }
            if queue
                < self
                    .pipe
                    .current_queue
            {
                self.pipe
                    .consumed += (self
                    .pipe
                    .current_queue
                    - queue) as u64;
            }
            self.pipe
                .current_queue = queue;
            self.pipe
                .max_queue = self
                .pipe
                .max_queue
                .max(queue);
        }

        /// Append one newline-terminated record and immediately flush the retained writer.
        /// Disarmed state, write, and flush failures remain distinct diagnostic errors.
        fn write_line(&mut self, line: &str) -> Result<(), ProbeError> {
            let writer = self
                .writer
                .as_mut()
                .ok_or(ProbeError::NotArmed)?;
            writeln!(writer, "{line}").map_err(ProbeError::TraceWrite)?;
            writer
                .flush()
                .map_err(ProbeError::TraceFlush)
        }

        /// Stop capture, drain pending observations to the file, and return the control summary line.
        /// Requires an active scenario and armed writer. I/O failure propagates after capture stops
        /// and the event queue has been taken; unwritten events are not replayed by a later report.
        ///
        /// # Errors
        /// Returns `NoScenario` before changing capture, or propagates trace write/flush errors after draining starts.
        fn write_report(&mut self) -> Result<String, ProbeError> {
            // Step 1: stop capture and take the queue before writing, so failed output never replays events.
            let scenario = self
                .scenario
                .ok_or(ProbeError::NoScenario)?;
            self.capture = false;
            let events = std::mem::take(&mut self.events);
            for event in events {
                self.write_line(&event.line(scenario))?;
            }

            // Step 2: format the frozen scalar summary, then flush the same bytes without the control prefix.
            let line = self.summary_line(scenario);
            self.write_line(line.trim_start_matches('%'))?;
            Ok(line)
        }

        /// Formats the summary's stable field table after event draining, without reading owners or doing I/O.
        /// Missing observations retain their literal sentinel rather than becoming inferred zeroes.
        fn summary_line(&self, scenario: Scenario) -> String {
            let before_free_queue = self
                .pipe
                .before_free_queue
                .map_or_else(|| "missing".to_string(), |queue| queue.to_string());
            let target_pane = self
                .control
                .target
                .map_or_else(|| "missing".to_string(), |target| format!("%{}", target.pane));
            let target_client_pid = self
                .control
                .target
                .map_or_else(
                    || "missing".to_string(),
                    |target| {
                        target
                            .client_pid
                            .to_string()
                    },
                );
            let (threshold_off_reason, threshold_off_queue, threshold_off_attached_clients) = self
                .control
                .threshold_off
                .map_or(("missing", "missing".to_string(), "missing".to_string()), |(queue, clients)| {
                    ("queue_threshold", queue.to_string(), clients.to_string())
                });
            let (recovery_reason, recovery_queue, recovery_attached_clients) = self
                .control
                .recovery
                .map_or(("missing", "missing".to_string(), "missing".to_string()), |(queue, clients)| {
                    ("queue_below_threshold", queue.to_string(), clients.to_string())
                });
            format!(
                "%soma-resource-probe-v1 kind=summary schema=2 scenario={} dropped={} control_target_pane={} control_target_client_pid={} control_write_line_calls={} control_flush_all_blocks_calls={} control_write_data_calls={} control_max_queue={} control_refill_8192={} control_off_at_or_above_512={} control_on_below_512_after_off={} control_threshold_off_reason={} control_threshold_off_queue={} control_threshold_off_attached_clients={} control_recovery_reason={} control_recovery_queue={} control_recovery_attached_clients={} pipe_enqueued={} pipe_consumed={} pipe_max_queue={} pipe_current_queue={} pipe_before_free_queue={} pipe_maintenance_off={}",
                scenario.name(),
                self.dropped_events,
                target_pane,
                target_client_pid,
                self.control
                    .write_line_calls,
                self.control
                    .flush_all_blocks_calls,
                self.control
                    .write_data_calls,
                self.control
                    .max_queue,
                u8::from(
                    self.control
                        .saw_refill_8192
                ),
                u8::from(
                    self.control
                        .saw_off_at_or_above_512
                ),
                u8::from(
                    self.control
                        .saw_on_below_512_after_off
                ),
                threshold_off_reason,
                threshold_off_queue,
                threshold_off_attached_clients,
                recovery_reason,
                recovery_queue,
                recovery_attached_clients,
                self.pipe
                    .enqueued,
                self.pipe
                    .consumed,
                self.pipe
                    .max_queue,
                self.pipe
                    .current_queue,
                before_free_queue,
                self.pipe
                    .maintenance_off,
            )
        }
    }

    thread_local! {
        static STATE: RefCell<ProbeState> = RefCell::new(ProbeState::default());
    }

    /// Claim only the exact internal request prefix or that prefix followed by a space.
    pub fn is_request(line: &[u8]) -> bool {
        line == REQUEST_PREFIX || line.starts_with(&[REQUEST_PREFIX, b" "].concat())
    }

    /// Recognize the snapshot prefix before request parsing so spare ingress is released first.
    fn is_snapshot_request(line: &[u8]) -> bool {
        line.starts_with(SNAPSHOT_PREFIX)
    }

    /// Answer a probe request that arrived as a control line; `None` means the line
    /// is an ordinary command. A snapshot first returns the reader's spare ingress
    /// capacity so the report does not count it.
    pub fn answer_request(
        line: &[u8],
        release_idle_ingress: impl FnOnce(),
        collect_snapshot: impl FnOnce() -> NativeResourceSnapshot,
    ) -> Option<String> {
        if !is_request(line) {
            return None;
        }
        if is_snapshot_request(line) {
            release_idle_ingress();
        }
        Some(handle_request(line, collect_snapshot))
    }

    /// Handle a claimed diagnostic line, converting failures into sanitized internal control error responses.
    fn handle_request(line: &[u8], collect_snapshot: impl FnOnce() -> NativeResourceSnapshot) -> String {
        match handle_request_inner(line, collect_snapshot) {
            Ok(response) => response,
            Err(error) => {
                format!("%soma-resource-probe-v1 kind=error schema=1 message={}", sanitize(&error.to_string()))
            }
        }
    }

    /// Parse reset/snapshot/report requests and perform their diagnostic state or file operations.
    /// Invalid fields return specific request errors; snapshots collect current resources and
    /// write them through the armed probe, while resets select fresh capture and reports drain it.
    fn handle_request_inner(
        line: &[u8],
        collect_snapshot: impl FnOnce() -> NativeResourceSnapshot,
    ) -> Result<String, ProbeError> {
        let fields: Vec<&[u8]> = line
            .split(|byte| *byte == b' ')
            .collect();
        match fields.as_slice() {
            [prefix, b"reset", b"control", pane, client_pid] if *prefix == REQUEST_PREFIX => {
                let pane = parse_pane_id(pane)?;
                let client_pid = parse_positive_i32(client_pid, "control client pid")?;
                let target = ControlTarget {
                    pane,
                    client_pid,
                };
                STATE.with(|state| {
                    state
                        .borrow_mut()
                        .reset(Scenario::Control, Some(target))
                })?;
                Ok(format!(
                    "%soma-resource-probe-v1 kind=reset schema=1 scenario=control target_pane=%{pane} target_client_pid={client_pid}"
                ))
            }
            [prefix, b"reset", scenario] if *prefix == REQUEST_PREFIX => {
                let scenario = Scenario::parse(scenario).ok_or(ProbeError::ScenarioInvalid)?;
                if scenario == Scenario::Control {
                    return Err(ProbeError::ControlTargetMissing);
                }
                STATE.with(|state| {
                    state
                        .borrow_mut()
                        .reset(scenario, None)
                })?;
                Ok(format!("%soma-resource-probe-v1 kind=reset schema=1 scenario={}", scenario.name()))
            }
            [prefix, b"snapshot", label] if *prefix == REQUEST_PREFIX => {
                if label.is_empty()
                    || label.len() > 32
                    || !label
                        .iter()
                        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
                {
                    return Err(ProbeError::SnapshotLabelInvalid);
                }
                let label = std::str::from_utf8(label).map_err(|_| ProbeError::SnapshotLabelInvalid)?;
                let response = format!(
                    "%soma-resource-probe-v1 kind=resource schema=5 label={label} {}",
                    collect_snapshot().fields()
                );
                STATE.with(|state| {
                    state
                        .borrow_mut()
                        .write_line(response.trim_start_matches('%'))
                })?;
                Ok(response)
            }
            [prefix, b"report"] if *prefix == REQUEST_PREFIX => STATE.with(|state| {
                state
                    .borrow_mut()
                    .write_report()
            }),
            _ => Err(ProbeError::RequestInvalid),
        }
    }

    /// Parse a public pane ID with the required percent prefix, allowing zero.
    /// Missing prefix is distinct from malformed UTF-8, invalid numeric text, or u32 overflow.
    fn parse_pane_id(value: &[u8]) -> Result<u32, ProbeError> {
        let digits = value
            .strip_prefix(b"%")
            .ok_or(ProbeError::PanePrefixMissing)?;
        let value = std::str::from_utf8(digits).map_err(|_| ProbeError::PaneInvalid)?;
        value
            .parse()
            .map_err(|_| ProbeError::PaneInvalid)
    }

    /// Parse a strictly positive diagnostic number, preserving its field label on any parse/range failure.
    fn parse_positive_i32(value: &[u8], label: &'static str) -> Result<i32, ProbeError> {
        let value = std::str::from_utf8(value).map_err(|_| ProbeError::PositiveNumberInvalid(label))?;
        let value = value
            .parse()
            .map_err(|_| ProbeError::PositiveNumberInvalid(label))?;
        if value <= 0 {
            return Err(ProbeError::PositiveNumberInvalid(label));
        }
        Ok(value)
    }

    /// Replace characters outside the diagnostic error field's ASCII token alphabet with underscores.
    fn sanitize(message: &str) -> String {
        message
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | '/') {
                    character
                } else {
                    '_'
                }
            })
            .collect()
    }

    /// Read a queue depth before the operation an `observe_*` call reports on.
    pub fn measure(read: impl FnOnce() -> usize) -> usize {
        read()
    }

    /// Measure post-operation byte backlog and update evidence only for the selected client PID.
    /// Refill, low-water crossings, and new maxima determine trace sampling; this does not limit
    /// the queue or advance source/physical offsets. The measurement closure is always evaluated.
    pub fn observe_control_queue(
        client_pid: i32,
        stage: &'static str,
        before: usize,
        after: impl FnOnce() -> usize,
    ) {
        let after = after();
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            if state
                .control
                .target
                .map(|target| target.client_pid)
                != Some(client_pid)
            {
                return;
            }
            match stage {
                "control_write_line" => {
                    state
                        .control
                        .write_line_calls += 1
                }
                "control_flush_all_blocks" => {
                    state
                        .control
                        .flush_all_blocks_calls += 1
                }
                "control_write_data" => {
                    state
                        .control
                        .write_data_calls += 1
                }
                _ => {}
            }
            let previous_max = state
                .control
                .max_queue;
            state
                .control
                .max_queue = previous_max
                .max(before)
                .max(after);
            if stage == "control_write_data" && after >= 8192 {
                state
                    .control
                    .saw_refill_8192 = true;
            }
            let crossed_low = before < 512 && after >= 512;
            let crossed_refill = before < 8192 && after >= 8192;
            let grew_maximum = after > previous_max;
            if before != after
                && (stage != "control_write_data" || crossed_low || crossed_refill || grew_maximum)
            {
                state.push(|seq| TraceEvent::ControlQueue {
                    seq,
                    client_pid,
                    stage,
                    before,
                    after,
                });
            }
        });
    }

    /// Retain the selected pane/client's decision for the immediately following maintenance call.
    /// Changed decisions also produce scalar trace evidence; identical ones still refresh the pending decision.
    pub fn observe_control_decision(
        pane: u32,
        client_pid: i32,
        queue: usize,
        off: bool,
        reason: ControlDecisionReason,
    ) {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            if state
                .control
                .target
                != Some(ControlTarget {
                    pane,
                    client_pid,
                })
            {
                return;
            }
            let current = (queue, off, reason);
            state
                .control
                .pending_target_decision = Some(current);
            if state
                .control
                .last_target_decision
                == Some(current)
            {
                return;
            }
            state
                .control
                .last_target_decision = Some(current);
            state
                .control
                .max_queue = state
                .control
                .max_queue
                .max(queue);
            state.push(|seq| TraceEvent::ControlDecision {
                seq,
                pane,
                client_pid,
                queue,
                off,
                reason,
            });
        });
    }

    /// `queues` reads the pane's input queue, whether it has a pipe, and the pipe's queue.
    /// Consumes the pending control decision even for a rejected observation, so later maintenance
    /// cannot reuse it. Threshold/recovery evidence requires the selected pane and exactly one
    /// attached client; observers never change the owner's read gate or consume buffered bytes.
    pub fn observe_pane_maintenance(
        pane: u32,
        attached_clients: u32,
        off: bool,
        queues: impl FnOnce() -> (usize, bool, usize),
    ) {
        // Step 1: sample owner queues before borrowing the probe, keeping observation closures re-entrant.
        let (input_queue, pipe_present, pipe_queue) = queues();
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            // Step 2: account pipe backlog before consuming the paired control decision at this boundary.
            if pipe_present {
                state.observe_pipe_queue(pane, pipe_queue);
            }
            if pipe_present && off {
                state
                    .pipe
                    .maintenance_off += 1;
            }
            state
                .control
                .observe_maintenance(pane, attached_clients, off);

            // Step 3: emit only changed gate/backlog evidence, after all summary counters reflect this observation.
            let control_changed = state
                .control
                .target
                .map(|target| target.pane)
                == Some(pane)
                && state
                    .control
                    .last_target_maintenance
                    != Some(off);
            let pipe_changed = pipe_present
                && state
                    .pipe
                    .last_maintenance_trace
                    != Some((pane, pipe_queue, off));
            if !control_changed && !pipe_changed {
                return;
            }
            if control_changed {
                state
                    .control
                    .last_target_maintenance = Some(off);
            }
            if pipe_changed {
                state
                    .pipe
                    .last_maintenance_trace = Some((pane, pipe_queue, off));
            }
            state.push(|seq| TraceEvent::Maintenance {
                seq,
                pane,
                attached_clients,
                input_queue,
                pipe_present,
                pipe_queue,
                off,
            });
        });
    }

    /// Measure backlog before/after owner enqueue and record accepted bytes separately from consumption.
    /// The measurement closure always runs; this observation neither writes the fd nor changes its queue.
    pub fn observe_pipe_enqueue(pane: u32, bytes: usize, before: usize, after: impl FnOnce() -> usize) {
        let after = after();
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.observe_pipe_queue(pane, before);
            state
                .pipe
                .enqueued += bytes as u64;
            state.observe_pipe_queue(pane, after);
            state.push(|seq| TraceEvent::PipeQueue {
                seq,
                stage: "enqueue",
                pane,
                bytes,
                queue: after,
            });
        });
    }

    /// `queue` is `None` when the pane has no pipe, which records nothing.
    /// An observed backlog change emits a stage-tagged record without inferring owner destruction.
    pub fn observe_pipe_queue(pane: u32, stage: &'static str, queue: impl FnOnce() -> Option<usize>) {
        let Some(queue) = queue() else {
            return;
        };
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            let previous = state
                .pipe
                .current_queue;
            state.observe_pipe_queue(pane, queue);
            if previous != queue {
                state.push(|seq| TraceEvent::PipeQueue {
                    seq,
                    stage,
                    pane,
                    bytes: 0,
                    queue,
                });
            }
        });
    }

    /// Observe retained backlog at the owner's actual before-drop boundary and record that boundary.
    /// Unlike a drained-queue observation, this explicitly sets before-free evidence; it closes no fd itself.
    pub fn observe_pipe_before_drop(pane: u32, queue: impl FnOnce() -> usize) {
        let queue = queue();
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.observe_pipe_queue(pane, queue);
            state
                .pipe
                .before_free_queue = Some(queue);
            state.push(|seq| TraceEvent::PipeQueue {
                seq,
                stage: "before_free",
                pane,
                bytes: 0,
                queue,
            });
        });
    }

    /// Record one stage of the shutdown boundary.
    ///
    /// The two phases are written from different places on purpose. `before` is
    /// taken when the driver begins its shutdown and still owns every stream and
    /// task, so it is a full census. `after` is written by the role epilogue, once
    /// the driver and the role process have been dropped; nothing is left to
    /// interrogate there, which is exactly why it reports the live task count and
    /// the lifetime witnesses alone. No snapshot can therefore be taken early
    /// enough to hide an owner.
    pub fn record_shutdown_phase(phase: &str, collect_snapshot: impl FnOnce() -> NativeResourceSnapshot) {
        write_shutdown_phase(phase, collect_snapshot());
    }

    /// Record what the role still owns once its driver and its process are gone.
    ///
    /// This is the other half of the `before` record taken inside
    /// `RoleDriver::shutdown`. It has to run from the role epilogue: the driver
    /// owns the resource table, so "did shutdown release everything" cannot be
    /// answered until the driver itself has been dropped.
    pub fn record_shutdown_completed(collect_snapshot: impl FnOnce() -> NativeResourceSnapshot) {
        write_shutdown_phase("after", collect_snapshot());
    }

    /// Emit a flushed shutdown census if the trace is armed, otherwise do nothing.
    /// An armed writer failure panics so diagnostic shutdown evidence cannot silently disappear.
    fn write_shutdown_phase(phase: &str, snapshot: NativeResourceSnapshot) {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            if state
                .writer
                .is_none()
            {
                return;
            }
            state
                .write_line(&format!(
                    "SOMA_RESOURCE_REPORT schema=5 kind=shutdown phase={phase} {}",
                    snapshot.fields()
                ))
                .unwrap_or_else(|error| {
                    panic!("failed to write internal resource probe shutdown-{phase} record: {error}")
                });
        });
    }

    /// Arms this thread's trace for this crate's tests.
    #[cfg(test)]
    pub(crate) mod trace_fixture {
        use super::*;

        /// Arms this thread's probe with a fresh trace file under `_ref/tmp`, returning its path.
        pub(crate) fn arm_test_trace(name: &str) -> PathBuf {
            let path = soma_test_harness::child_test::repo_root()
                .join("_ref/tmp")
                .join(format!("p3-io-{name}-{}.log", std::process::id()));
            STATE.with(|state| {
                *state.borrow_mut() = ProbeState {
                    writer: Some(BufWriter::new(File::create(&path).unwrap())),
                    ..ProbeState::default()
                };
            });
            path
        }
    }

    #[cfg(test)]
    mod tests {
        use super::trace_fixture::arm_test_trace;
        use super::*;

        #[test]
        fn snapshot_releases_idle_ingress_before_sampling_and_other_requests_do_not() {
            use soma_runtime::census::resource_census::collect_after_owners;
            use soma_runtime::witness::payload::Payload;

            let path = arm_test_trace("snapshot");
            assert!(
                answer_request(
                    b"display-message ordinary",
                    || panic!("ordinary release"),
                    || panic!("ordinary census")
                )
                .is_none()
            );
            let _ = answer_request(
                b"__soma-resource-probe-v1 report",
                || panic!("report release"),
                || panic!("report census"),
            );
            let held = Payload::hold(b"spare-reader-storage".len(), 32);
            let response = answer_request(
                b"__soma-resource-probe-v1 snapshot released",
                || drop(held),
                // Only the released payload is asserted, so no owner family needs to be required.
                || collect_after_owners(&[]),
            )
            .unwrap();
            assert!(response.contains("kind=resource"), "{response}");
            assert!(response.contains("payload_bytes=0 payload_storage=0"), "{response}");
            STATE.with(|state| *state.borrow_mut() = ProbeState::default());
            std::fs::remove_file(path).unwrap();
        }

        mod failures {
            use super::*;

            /// Given malformed pane IDs, when parsed, then prefix and numeric failures remain distinct.
            #[test]
            fn pane_rules_stay_distinct() {
                assert_eq!(
                    parse_pane_id(b"7")
                        .unwrap_err()
                        .to_string(),
                    "control pane must use %ID form"
                );
                for pane in [b"%".as_slice(), b"%x", b"%4294967296", b"%\xff"] {
                    assert_eq!(
                        parse_pane_id(pane)
                            .unwrap_err()
                            .to_string(),
                        "invalid control pane"
                    );
                }
                assert_eq!(parse_pane_id(b"%7").unwrap(), 7);
            }

            /// Given invalid client IDs, when parsed, then every numeric failure retains its label.
            #[test]
            fn positive_pid_required() {
                for value in [b"0".as_slice(), b"-1", b"x", b"2147483648", b"\xff"] {
                    assert_eq!(
                        parse_positive_i32(value, "control client pid")
                            .unwrap_err()
                            .to_string(),
                        "invalid control client pid"
                    );
                }
                assert_eq!(parse_positive_i32(b"42", "control client pid").unwrap(), 42);
            }

            /// Given an inactive probe, when output is requested, then the existing state rules are reported.
            #[test]
            fn inactive_output_refused() {
                let mut state = ProbeState::default();
                assert_eq!(
                    state
                        .write_line("record")
                        .unwrap_err()
                        .to_string(),
                    "probe is not armed"
                );
                assert_eq!(
                    state
                        .write_report()
                        .unwrap_err()
                        .to_string(),
                    "probe has no active scenario"
                );
            }
        }

        #[test]
        fn request_matching_does_not_claim_ordinary_commands() {
            assert!(is_request(b"__soma-resource-probe-v1 report"));
            assert!(!is_request(b"display-message __soma-resource-probe-v1"));
        }

        #[test]
        fn control_pressure_evidence_requires_selected_pane_client_and_threshold_reason() {
            let target = ControlTarget {
                pane: 7,
                client_pid: 4200,
            };
            STATE.with(|state| {
                let mut state = state.borrow_mut();
                *state = ProbeState::default();
                state.clear_scenario(Scenario::Control, Some(target));
            });

            observe_control_queue(4100, "control_write_data", 0, || 8192);
            observe_control_decision(7, 4100, 1024, true, ControlDecisionReason::QueueThreshold);
            observe_control_decision(7, 4200, 1024, true, ControlDecisionReason::PaneOff);
            observe_pane_maintenance(7, 1, true, || (0, false, 0));
            STATE.with(|state| {
                let state = state.borrow();
                assert!(
                    !state
                        .control
                        .saw_refill_8192
                );
                assert!(
                    !state
                        .control
                        .saw_off_at_or_above_512
                );
            });

            observe_control_queue(4200, "control_write_data", 0, || 8192);
            observe_control_decision(7, 4200, 1024, true, ControlDecisionReason::QueueThreshold);
            observe_pane_maintenance(7, 2, true, || (0, false, 0));
            STATE.with(|state| {
                assert!(
                    !state
                        .borrow()
                        .control
                        .saw_off_at_or_above_512
                )
            });
            observe_pane_maintenance(7, 1, true, || (0, false, 0));
            STATE.with(|state| {
                assert_eq!(
                    state
                        .borrow()
                        .control
                        .threshold_off,
                    None
                )
            });
            observe_control_decision(7, 4200, 1024, true, ControlDecisionReason::QueueThreshold);
            observe_pane_maintenance(7, 1, true, || (0, false, 0));
            observe_control_decision(7, 4200, 128, false, ControlDecisionReason::QueueBelowThreshold);
            observe_pane_maintenance(7, 2, false, || (0, false, 0));
            observe_control_decision(7, 4100, 128, false, ControlDecisionReason::QueueBelowThreshold);
            observe_pane_maintenance(7, 1, false, || (0, false, 0));
            STATE.with(|state| {
                assert_eq!(
                    state
                        .borrow()
                        .control
                        .recovery,
                    None
                )
            });
            observe_control_decision(7, 4200, 128, false, ControlDecisionReason::QueueBelowThreshold);
            observe_pane_maintenance(8, 1, false, || (0, false, 0));
            observe_pane_maintenance(7, 1, false, || (0, false, 0));
            STATE.with(|state| {
                assert_eq!(
                    state
                        .borrow()
                        .control
                        .recovery,
                    None
                )
            });
            observe_control_decision(7, 4200, 128, false, ControlDecisionReason::QueueBelowThreshold);
            observe_pane_maintenance(7, 1, false, || (0, false, 0));

            STATE.with(|state| {
                let state = state.borrow();
                assert!(
                    state
                        .control
                        .saw_refill_8192
                );
                assert_eq!(
                    state
                        .control
                        .threshold_off,
                    Some((1024, 1))
                );
                assert_eq!(
                    state
                        .control
                        .recovery,
                    Some((128, 1))
                );
                assert!(
                    state
                        .control
                        .saw_on_below_512_after_off
                );
            });
        }

        #[test]
        fn scenario_reset_clears_selected_control_observers() {
            let mut state = ProbeState::default();
            state.clear_scenario(
                Scenario::Control,
                Some(ControlTarget {
                    pane: 9,
                    client_pid: 4300,
                }),
            );
            state
                .control
                .saw_refill_8192 = true;
            state
                .control
                .threshold_off = Some((512, 1));
            state
                .control
                .pending_target_decision = Some((512, true, ControlDecisionReason::QueueThreshold));

            state.clear_scenario(Scenario::Pipe, None);

            assert_eq!(
                state
                    .control
                    .target,
                None
            );
            assert!(
                !state
                    .control
                    .saw_refill_8192
            );
            assert_eq!(
                state
                    .control
                    .threshold_off,
                None
            );
            assert_eq!(
                state
                    .control
                    .pending_target_decision,
                None
            );
        }

        #[test]
        fn target_ids_required() {
            assert_eq!(parse_pane_id(b"%7").unwrap(), 7);
            assert!(parse_pane_id(b"7").is_err());
            assert_eq!(parse_positive_i32(b"4200", "control client pid").unwrap(), 4200);
            assert!(parse_positive_i32(b"0", "control client pid").is_err());
        }

        #[test]
        fn drained_queue_is_not_evidence_of_a_free_boundary() {
            STATE.with(|state| {
                *state.borrow_mut() = ProbeState {
                    capture: true,
                    scenario: Some(Scenario::Pipe),
                    ..ProbeState::default()
                };
            });
            observe_pipe_enqueue(1, 32, 0, || 32);
            observe_pipe_queue(1, "destroy_ready", || Some(0));
            STATE.with(|state| {
                assert_eq!(
                    state
                        .borrow()
                        .pipe
                        .before_free_queue,
                    None
                )
            });
            observe_pipe_before_drop(1, || 0);
            STATE.with(|state| {
                assert_eq!(
                    state
                        .borrow()
                        .pipe
                        .before_free_queue,
                    Some(0)
                )
            });
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(not(soma_internal_resource_probe))]
    #[test]
    fn ordinary_probe_does_not_read_or_release_owner_state() {
        assert!(
            super::imp::answer_request(
                b"__soma-resource-probe-v1 snapshot ignored",
                || panic!("ordinary probe released ingress"),
                || panic!("ordinary probe sampled a census")
            )
            .is_none()
        );
        let _ = super::imp::measure(|| panic!("ordinary probe sampled a queue"));
        super::imp::record_shutdown_phase("before", || panic!("ordinary probe sampled shutdown"));
        super::imp::record_shutdown_completed(|| panic!("ordinary probe sampled the after census"));
    }
}

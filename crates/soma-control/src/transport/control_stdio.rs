//! A control client's stdio: resource-table streams for input and pollable output, or a synchronous sink.
//!
//! Mirrors the `read_event`/`write_event` pair `control_start()` creates in upstream `control.c`; `-CC`
//! writes through its input stream, as upstream aliases the two bufferevents.

use std::io::Write;
use std::mem;
use std::rc::Rc;

use soma_resource::handle::Handle;
use soma_resource::kind::Fd;
use soma_resource::port::Port;
use soma_turn::condition::{CondRef, Conditions};
use soma_turn::scope::Scope;

/// Command input the role opened for a control client.
pub enum ControlInput {
    /// Identification supplied no stdin.
    Missing,
    /// The descriptor could not join the role's reactor; reported once reads are enabled.
    Failed,
    /// The open stream; with `-CC` it also carries all output.
    Stream(Handle<Fd>),
}

/// Where a control client's framed output goes.
#[derive(Default)]
pub enum ControlOutput {
    /// No output descriptor; framed bytes are dropped.
    #[default]
    Unavailable,
    /// `-CC`: output shares the input stream.
    Input,
    /// stdout could not join the role's reactor; reported on the first start pass.
    Failed,
    /// A pollable stdout stream.
    Stream(Handle<Fd>),
    /// A descriptor the reactor cannot poll, such as a regular file, written synchronously.
    Immediate(ImmediateOutput),
}

/// A synchronously written sink that latches failure for the client's next dispatch.
pub struct ImmediateOutput {
    sink: Box<dyn Write>,
    failed: bool,
}

impl ImmediateOutput {
    /// Takes ownership of the sink; dropping the output closes it.
    pub fn new(sink: Box<dyn Write>) -> Self {
        Self {
            sink,
            failed: false,
        }
    }

    /// A failed write may have consumed a prefix; dispatch requests exit rather than retrying here.
    fn write(&mut self, bytes: &[u8]) {
        if self
            .sink
            .write_all(bytes)
            .is_err()
        {
            self.failed = true;
        }
    }
}

/// Wakes the client's session and output tasks; it lives as long as the client's control state.
pub(crate) struct ControlWake {
    conditions: Rc<Conditions>,
    cond: CondRef,
}

impl ControlWake {
    /// Issues a fresh condition in the store's table.
    pub(crate) fn new(conditions: &Rc<Conditions>) -> Self {
        Self {
            conditions: Rc::clone(conditions),
            cond: conditions.insert(),
        }
    }

    fn notify(&self) {
        self.conditions
            .notify(self.cond);
    }
}

impl Drop for ControlWake {
    /// Removing the condition wakes any task still waiting on it, so it can observe the closed state.
    fn drop(&mut self) {
        self.conditions
            .remove(self.cond);
    }
}

/// The client's descriptors and the tasks that serve them, plus the read and encode state those tasks wait on.
#[derive(Default)]
pub(crate) struct ControlStdio {
    input: Option<Handle<Fd>>,
    input_failed: bool,
    output: ControlOutput,
    tasks: Scope,
    started: bool,
    wake: Option<ControlWake>,
    read_ready: bool,
    reading_stopped: bool,
    read_eof_pending: bool,
    encode_requested: bool,
}

/// The streams a control client's tasks serve, handed out once by the start pass.
pub struct ControlStreams<'a> {
    input: Option<Port<Fd>>,
    output: Option<Port<Fd>>,
    wake: Option<(&'a Rc<Conditions>, CondRef)>,
    tasks: &'a mut Scope,
}

impl ControlStreams<'_> {
    /// The command input stream, if it opened.
    pub fn input(&self) -> Option<Port<Fd>> {
        self.input
            .clone()
    }

    /// The pollable output stream, if any; with `-CC` it is the input stream.
    pub fn output(&self) -> Option<Port<Fd>> {
        self.output
            .clone()
    }

    /// The condition the client's tasks wait on for readiness and encode requests.
    pub fn wake(&self) -> Option<(&Rc<Conditions>, CondRef)> {
        self.wake
    }

    /// Cancellation ownership for the tasks; stopping control mode closes it.
    pub fn tasks(&mut self) -> &mut Scope {
        self.tasks
    }
}

impl ControlStdio {
    /// Takes the opened descriptors, assigning input before output as `control_start()` does.
    pub(crate) fn install(&mut self, input: ControlInput, output: ControlOutput) {
        match input {
            ControlInput::Missing => {}
            ControlInput::Failed => self.input_failed = true,
            ControlInput::Stream(handle) => self.input = Some(handle),
        }
        self.output = output;
    }

    /// Attaches the condition the client's tasks wait on.
    pub(crate) fn set_wake(&mut self, wake: ControlWake) {
        self.wake = Some(wake);
    }

    /// Queues framed bytes on the output stream or writes them to the immediate sink; without output they are
    /// dropped. Like upstream `bufferevent_write()`, queuing does not acknowledge a physical write.
    pub(crate) fn write(&mut self, bytes: &[u8]) {
        if let ControlOutput::Immediate(output) = &mut self.output {
            output.write(bytes);
            return;
        }
        if let Some(output) = self.output_port() {
            output.write(bytes);
        }
    }

    /// Encoded bytes still queued on the output stream (upstream `EVBUFFER_LENGTH(write_event->output)`).
    /// Immediate and unavailable outputs hold none.
    pub(crate) fn pending_write(&self) -> usize {
        self.output_port()
            .map_or(0, |output| output.pending_write())
    }

    /// The output stream's operations while the role's table is alive.
    fn output_port(&self) -> Option<Port<Fd>> {
        self.output_handle()?
            .port()
    }

    /// The handle output is queued on: stdout, or stdin for `-CC`.
    fn output_handle(&self) -> Option<&Handle<Fd>> {
        match &self.output {
            ControlOutput::Stream(handle) => Some(handle),
            ControlOutput::Input => self
                .input
                .as_ref(),
            ControlOutput::Unavailable | ControlOutput::Failed | ControlOutput::Immediate(_) => None,
        }
    }

    /// Whether output goes through the input stream (`-CC`), so an output failure ends input too.
    pub(crate) fn output_is_input(&self) -> bool {
        matches!(self.output, ControlOutput::Input)
    }

    /// The immediate sink's latched write failure; streams report failures through their tasks.
    pub(crate) fn immediate_failed(&self) -> bool {
        matches!(&self.output, ControlOutput::Immediate(output) if output.failed)
    }

    /// Asks for output encoding at the low watermark (upstream `bufferevent_enable(EV_WRITE)`). A pollable
    /// output's task does it; otherwise the next dispatch does.
    pub(crate) fn request_encode(&mut self) {
        if mem::replace(&mut self.encode_requested, true) {
            return;
        }
        if self
            .output_handle()
            .is_some()
        {
            self.notify();
        }
    }

    /// Consumes an encode request served by dispatch, which only outputs without a stream have.
    pub(crate) fn take_dispatch_encode(&mut self) -> bool {
        self.output_handle()
            .is_none()
            && mem::take(&mut self.encode_requested)
    }

    /// Consumes an encode request served by the output task.
    pub(crate) fn take_stream_encode(&mut self) -> bool {
        mem::take(&mut self.encode_requested)
    }

    /// Whether an encode request is waiting for the output task.
    pub(crate) fn encode_requested(&self) -> bool {
        self.encode_requested
    }

    /// Enables reads after the initial command (`control_ready()`).
    pub(crate) fn set_read_ready(&mut self) {
        if !mem::replace(&mut self.read_ready, true) {
            self.notify();
        }
    }

    /// Whether reads are enabled and not yet stopped by discard.
    pub(crate) fn read_ready(&self) -> bool {
        self.read_ready
    }

    /// Stops reading for good, as upstream disables `EV_READ` in `control_discard()` and never re-enables it.
    pub(crate) fn stop_reading(&mut self) {
        if !mem::replace(&mut self.reading_stopped, true) {
            self.notify();
        }
    }

    /// Wakes the client's tasks only on an actual state change. Exit maintenance repeats `discard()` every turn,
    /// and a wake each time would keep the role runnable so it never yields to the reactor.
    fn notify(&self) {
        if let Some(wake) = &self.wake {
            wake.notify();
        }
    }

    /// Whether discard has stopped reading.
    pub(crate) fn reading_stopped(&self) -> bool {
        self.reading_stopped
    }

    /// Records input EOF or failure for the next dispatch, which requests exit after encoding pending output.
    pub(crate) fn set_read_eof_pending(&mut self) {
        self.read_eof_pending = true;
    }

    /// Consumes the deferred EOF request.
    pub(crate) fn take_read_eof_pending(&mut self) -> bool {
        mem::take(&mut self.read_eof_pending)
    }

    /// Hands out the streams for their tasks exactly once, after any descriptor failure has been reported.
    /// An input that failed to open is reported only once reads are enabled, as upstream opens no read
    /// event before `control_ready()`; `-CC` reports it at once because its output fails with it.
    pub(crate) fn start(&mut self) -> Option<ControlStreams<'_>> {
        if self.started {
            return None;
        }
        self.started = true;
        let input = self
            .input
            .as_ref()
            .and_then(Handle::port);
        let output = self.output_port();
        let wake = self
            .wake
            .as_ref()
            .map(|wake| (&wake.conditions, wake.cond));
        Some(ControlStreams {
            input,
            output,
            wake,
            tasks: &mut self.tasks,
        })
    }

    /// Reports a descriptor that failed to open, once: stdout at once, stdin once reads are enabled.
    pub(crate) fn take_open_failure(&mut self) -> bool {
        let input = self.input_failed && (self.read_ready || matches!(self.output, ControlOutput::Input));
        let output = matches!(self.output, ControlOutput::Failed);
        if input {
            self.input_failed = false;
        }
        if output {
            self.output = ControlOutput::Unavailable;
        }
        input || output
    }

    /// Ends control I/O as `control_stop()` frees the bufferevents: tasks are cancelled, then output and input
    /// close in that order with any unwritten bytes discarded, and finally the wake condition is removed.
    pub(crate) fn close(&mut self) {
        self.tasks
            .close();
        drop(mem::take(&mut self.output));
        drop(
            self.input
                .take(),
        );
        drop(
            self.wake
                .take(),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::os::unix::net::UnixStream;
    use std::pin::pin;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Wake, Waker};

    use soma_resource::io::Io;
    use soma_resource::kind::Fd;
    use soma_runtime::runtime_startup;
    use soma_runtime::stream::fd_stream::FdStream;
    use soma_turn::condition::Conditions;

    use super::{ControlInput, ControlOutput, ControlStdio, ControlWake};

    /// Counts wakes delivered to a task waiting on the client's condition.
    #[derive(Default)]
    struct WakeCount(AtomicUsize);

    impl Wake for WakeCount {
        fn wake(self: Arc<Self>) {
            self.0
                .fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Given a task that re-registers after every wake, when the same state change repeats each turn (an exiting
    /// client's `discard()` from every client loop), then only the first change wakes it; repeated wakes would keep
    /// the role runnable forever and starve the reactor.
    #[test]
    fn repeated_state_changes_wake_the_tasks_once() {
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let io = Rc::new(Io::default());
        let changes: [fn(&mut ControlStdio); 3] =
            [ControlStdio::stop_reading, ControlStdio::set_read_ready, ControlStdio::request_encode];
        for change in changes {
            let conditions = Rc::new(Conditions::default());
            let wake = ControlWake::new(&conditions);
            let cond = wake.cond;
            // Encode requests wake only a task serving a pollable output stream.
            let (stdout, _peer) = UnixStream::pair().unwrap();
            let output = io.open::<Fd>(Box::new(FdStream::new(stdout.into()).unwrap()));
            let mut stdio = ControlStdio::default();
            stdio.install(ControlInput::Missing, ControlOutput::Stream(output));
            stdio.set_wake(wake);
            let count = Arc::new(WakeCount::default());
            let waker = Waker::from(Arc::clone(&count));
            let mut context = Context::from_waker(&waker);
            for _ in 0..3 {
                // The waiting task polls again after each wake, registering its waker anew.
                let mut wait = pin!(conditions.until(cond, || false));
                assert!(
                    wait.as_mut()
                        .poll(&mut context)
                        .is_pending()
                );
                change(&mut stdio);
            }
            assert_eq!(
                count
                    .0
                    .load(Ordering::Relaxed),
                1
            );
        }
    }
}

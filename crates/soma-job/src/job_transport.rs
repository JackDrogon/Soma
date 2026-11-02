/*****************************************************************************
 * Copyright (c) 2007 Nicholas Marriott <nicm@users.sourceforge.net>
 *
 * Permission to use, copy, modify, and distribute this software for any
 * purpose with or without fee is hereby granted, provided that the above
 * copyright notice and this permission notice appear in all copies.
 *
 * THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
 * WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
 * MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
 * ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
 * WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER IN
 * AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
 * OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
 ****************************************************************************/

use soma_runtime::channel;
use soma_runtime::channel::queued::Queued;
use soma_runtime::flow::transit_bytes::TransitBytes;
use soma_runtime::flow::write_protocol::ResourceEpoch;
use soma_runtime::io_terminal::StreamTerminalCause;

const JOB_EVENT_CAPACITY: usize = 64;

/// Owner intent observed by a job transport task; `Close` cancels I/O rather than draining or reaping.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobControl {
    /// Allows the task to continue servicing its current I/O routes.
    Running,
    /// Requests cancelled termination without draining output or reaping the child.
    Close,
}

/// Transport progress delivered in channel order to the role's synchronous job owner.
/// Every event names its resource epoch; output bytes move with the event, while terminal events
/// describe I/O completion only and do not imply that the server reaper has observed child exit.
pub enum JobDriverEvent {
    /// Transfers newly read child output for buffering and possible owner notification.
    Output {
        /// Endpoint epoch used to reject events whose job has already been released.
        source: ResourceEpoch,
        /// Owned by the event until the driver hands it to the job or endpoint
        /// owner, which then reports the same bytes from its own buffer.
        bytes: TransitBytes,
    },
    /// Wakes the role after writes advance so it can continue lifecycle processing.
    WriteProgress {
        /// Endpoint epoch identifying the job whose write side made progress.
        source: ResourceEpoch,
    },
    /// Reports transport termination independently of child reaping.
    Terminal {
        /// Endpoint epoch identifying the job whose I/O has terminated.
        source: ResourceEpoch,
        /// Observed EOF, cancellation or I/O failure, not the child's wait status.
        cause: StreamTerminalCause,
    },
}

/// Every byte a job event carries is already witnessed by the transit buffer
/// inside it, so the channel adds nothing of its own.
impl Queued for JobDriverEvent {
    #[cfg(soma_internal_resource_probe)]
    fn queued_payload(&self) -> (usize, usize) {
        (0, 0)
    }
}

/// Cloneable task-to-role route for owned job progress events.
pub type JobEventSender = channel::sender::Sender<JobDriverEvent>;
/// Driver-owned receiving end of the shared job progress route.
pub type JobEventReceiver = channel::receiver::Receiver<JobDriverEvent>;
/// Job-owner capability for queueing bytes to the child's input stream.
pub(crate) type JobOutputSender = channel::sender::Sender<Vec<u8>>;

/// Creates the bounded progress route shared by job tasks and the role driver.
pub fn job_event_channel() -> (JobEventSender, JobEventReceiver) {
    channel::sender::bounded(JOB_EVENT_CAPACITY)
}

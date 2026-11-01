use std::collections::VecDeque;
use std::io;

use rustix::io as rustix_io;
use rustix::io::write as fd_write;
use soma_runtime::flow::write_protocol::ResourceEpoch;
use soma_runtime::identity::ResourceId;
use soma_runtime::io_resources::io_resources::IoResources;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::watch;

use super::file_transport::FileOutputSender;

/// File-owned native service handles; the resource table owns descriptors and
/// tasks. Immediate writes retain partial chunks; pollable writes retain only
/// channel backlog, while `unwritten` includes bytes already handed to tasks.
pub(super) enum ClientFileIo {
    ImmediateRead {
        resource: ResourceId,
    },
    ImmediateWrite {
        resource: ResourceId,
        pending: VecDeque<(Vec<u8>, usize)>,
        close_requested: bool,
    },
    PollableRead {
        resource: ResourceId,
        source: ResourceEpoch,
        cancel: watch::Sender<bool>,
    },
    PollableWrite {
        resource: ResourceId,
        source: ResourceEpoch,
        output: Option<FileOutputSender>,
        // Retain the sender so its receiver does not observe cancellation before output drains.
        _cancel_guard: watch::Sender<bool>,
        // Chunks the bounded task channel could not take yet; flushed on every
        // write progress. `None` output means close was requested.
        backlog: VecDeque<Vec<u8>>,
        close_requested: bool,
        // Bytes accepted but not yet written to the fd; the upstream
        // equivalent is EVBUFFER_LENGTH(cf->event->output).
        unwritten: usize,
    },
}

impl ClientFileIo {
    /// Pumps FIFO backlog into the bounded writer channel. Full queues retain
    /// their front chunk; closed channels drop backlog and return EIO. A close
    /// request drops the sender only after backlog drains, preserving data order.
    pub(super) fn flush_pollable_write(&mut self) -> io::Result<()> {
        let ClientFileIo::PollableWrite {
            output,
            backlog,
            close_requested,
            ..
        } = self
        else {
            return Ok(());
        };
        let Some(sender) = output.as_ref() else { return Ok(()) };
        let mut result = Ok(());
        while let Some(chunk) = backlog.pop_front() {
            match sender.try_send(chunk) {
                Ok(()) => {}
                Err(TrySendError::Full(chunk)) => {
                    backlog.push_front(chunk);
                    return Ok(());
                }
                Err(TrySendError::Closed(_)) => {
                    result = Err(io::Error::from(rustix_io::Errno::IO));
                    backlog.clear();
                    break;
                }
            }
        }
        if *close_requested {
            output.take();
        }
        result
    }

    /// Services one immediate-write chunk with its partial cursor, clearing
    /// pending data on syscall/resource failure. Returns the I/O result and
    /// whether a requested close has drained; other modes are unchanged.
    pub(super) fn write_immediate(&mut self, resources: &mut IoResources) -> (io::Result<()>, bool) {
        let Self::ImmediateWrite {
            resource,
            pending,
            close_requested,
        } = self
        else {
            return (Ok(()), false);
        };
        let Some((bytes, cursor)) = pending.front_mut() else {
            return (Ok(()), *close_requested);
        };
        let result = match resources.descriptor(*resource) {
            Err(_) => Err(io::Error::from(rustix_io::Errno::IO)),
            Ok(descriptor) => match fd_write(descriptor, &bytes[*cursor..]) {
                Ok(0) => Err(io::Error::from(rustix_io::Errno::IO)),
                Ok(written) => {
                    *cursor += written;
                    if *cursor == bytes.len() {
                        pending.pop_front();
                    }
                    Ok(())
                }
                Err(error) => Err(error.into()),
            },
        };
        if result.is_err() {
            pending.clear();
        }
        (result, *close_requested && pending.is_empty())
    }
}

use crate::ipc::WIRE_INT_SIZE;
use crate::ipc::codec::{MAX_IMSGSIZE, WIRE_HEADER_LEN};

pub(super) const STDIN_FD: i32 = 0;
pub(super) const STDOUT_FD: i32 = 1;
pub(super) const STDERR_FD: i32 = 2;
pub(super) const STREAM_MESSAGE_SIZE: usize = WIRE_INT_SIZE;
pub(super) const MAX_FILE_PAYLOAD: usize = MAX_IMSGSIZE as usize - WIRE_HEADER_LEN;

/// Appends payload while allocating at least one byte for an initially empty
/// buffer, preserving the empty-file convention of the former evbuffer path.
pub(super) fn file_append(buffer: &mut Vec<u8>, bytes: &[u8]) {
    let required = if bytes.is_empty() && buffer.capacity() == 0 {
        1
    } else {
        bytes.len()
    };
    buffer.reserve(required);
    buffer.extend_from_slice(bytes);
}

/// Consumes a callback/push prefix; consuming all bytes releases the allocation
/// instead of retaining an empty buffer. Oversized consumption also drains all.
pub(super) fn file_drain(buffer: &mut Vec<u8>, length: usize) {
    if length >= buffer.len() {
        *buffer = Vec::new();
    } else if length != 0 {
        buffer.drain(..length);
    }
}

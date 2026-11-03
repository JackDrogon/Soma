use std::future::Future;
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::pin::{Pin, pin};
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use soma_resource::handle::{Handle, Ref};
use soma_resource::io::Io;
use soma_resource::kind::ByteStream;
use soma_runtime::stream::blocking_fd_stream::BlockingFdStream;

/// Uses inline descriptor writes for these small synchronous payloads; nonblocking peers fail instead of hanging.
pub(crate) fn open<K: ByteStream>(io: &Rc<Io>) -> (Handle<K>, UnixStream) {
    let (stream, peer) = UnixStream::pair().unwrap();
    stream
        .set_nonblocking(/* nonblocking */ true)
        .unwrap();
    peer.set_nonblocking(/* nonblocking */ true)
        .unwrap();

    (io.open(Box::new(BlockingFdStream::new(stream.into()))), peer)
}

/// Polls once so incomplete operations fail assertions instead of hanging a synchronous test.
pub(crate) fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}

/// Flushes a sub-capacity payload in one I/O loop service and checks the peer's exact bytes.
pub(crate) fn assert_output<K: ByteStream>(io: &Rc<Io>, r: Ref<K>, peer: &mut UnixStream, expected: &[u8]) {
    // The test and this short-lived I/O loop share only the resource table.
    let port = io.port(r);
    let mut io_loop = pin!(
        port.clone()
            .io_loop()
    );
    assert!(poll_once(io_loop.as_mut()).is_pending());
    assert_eq!(port.pending_write(), 0);
    let mut actual = vec![0; expected.len()];
    peer.read_exact(&mut actual)
        .unwrap();
    assert_eq!(actual, expected);
}

use std::future::Future;
use std::io;
use std::pin::{Pin, pin};
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use soma_resource::handle::{Handle, Ref};
use soma_resource::io::Io;
use soma_resource::kind::ByteStream;
use soma_resource::stream::Stream;
use tokio::io::{self as tokio_io, AsyncRead, AsyncWrite, DuplexStream, ReadBuf};

/// In-memory stream implementing the resource boundary without a runtime dependency.
struct MemoryStream(DuplexStream);

impl AsyncRead for MemoryStream {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncWrite for MemoryStream {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

impl Stream for MemoryStream {}

/// Opens a small stream whose peer can observe pane writes without any OS descriptor.
pub(crate) fn open<K: ByteStream>(io: &Rc<Io>) -> (Handle<K>, DuplexStream) {
    let (stream, peer) = tokio_io::duplex(64);
    (io.open(Box::new(MemoryStream(stream))), peer)
}

/// Polls once so incomplete operations fail assertions instead of hanging a synchronous test.
pub(crate) fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}

/// Flushes a sub-capacity payload in one I/O loop service and checks the peer's exact bytes.
pub(crate) fn assert_output<K: ByteStream>(io: &Rc<Io>, r: Ref<K>, peer: &mut DuplexStream, expected: &[u8]) {
    use tokio::io::AsyncReadExt;

    // The test and this short-lived I/O loop share only the resource table.
    let port = io.port(r);
    let mut io_loop = pin!(
        port.clone()
            .io_loop()
    );
    assert!(poll_once(io_loop.as_mut()).is_pending());
    assert_eq!(port.pending_write(), 0);
    let mut actual = vec![0; expected.len()];
    {
        let mut reading = pin!(peer.read_exact(&mut actual));
        assert!(matches!(poll_once(reading.as_mut()), Poll::Ready(Ok(_))));
    }
    assert_eq!(actual, expected);
}

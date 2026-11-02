use std::io as std_io;

use tokio::runtime::{Builder, Runtime};

/// Build the role's current-thread runtime with I/O and timer drivers enabled.
///
/// The caller owns driving and dropping the runtime and must create it after bootstrap
/// daemon forks. This does not install signal handlers or start tasks; builder errors
/// are returned to the role startup path.
///
/// # Examples
///
/// ```
/// use std::time::Duration;
///
/// let runtime = soma_runtime::runtime_startup::build_current_thread()?;
/// // The timer driver is enabled, so a sleep completes instead of panicking.
/// runtime.block_on(async { tokio::time::sleep(Duration::from_millis(1)).await });
/// # Ok::<(), std::io::Error>(())
/// ```
pub fn build_current_thread() -> std_io::Result<Runtime> {
    Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use tokio::io::unix::AsyncFd;
    use tokio::time::{sleep, timeout};

    use super::build_current_thread;

    const TEST_TIMEOUT: Duration = Duration::from_secs(2);

    #[test]
    fn current_thread_runtime_supports_io_and_time() -> io::Result<()> {
        let runtime = build_current_thread()?;
        let (reader, mut writer) = UnixStream::pair()?;
        reader.set_nonblocking(true)?;
        writer.set_nonblocking(true)?;

        // Keep a second owned handle only to drain the first readiness and force
        // AsyncFd::try_io to observe and clear a real WouldBlock result.
        let mut drain_reader = reader.try_clone()?;

        runtime.block_on(async move {
            timeout(TEST_TIMEOUT, async move {
                #[allow(
                    unsafe_code,
                    reason = "Tokio's only non-deprecated AsyncFd constructor is unsafe (I/O safety)"
                )]
                // SAFETY: the `UnixStream` owns its descriptor, and the `AsyncFd` owns the stream until it drops.
                let async_reader = unsafe { AsyncFd::register(reader) }.map_err(io::Error::from)?;
                sleep(Duration::from_millis(5)).await;

                writer.write_all(b"a")?;
                let mut readiness = async_reader
                    .readable()
                    .await?;

                let mut drained = [0; 1];
                drain_reader.read_exact(&mut drained)?;
                assert_eq!(drained, [b'a']);

                let mut empty = [0; 1];
                assert!(
                    readiness
                        .try_io(|stream| stream
                            .get_ref()
                            .read(&mut empty))
                        .is_err()
                );
                drop(readiness);

                writer.write_all(b"b")?;
                loop {
                    let mut readiness = async_reader
                        .readable()
                        .await?;
                    let mut received = [0; 1];
                    match readiness.try_io(|stream| {
                        stream
                            .get_ref()
                            .read(&mut received)
                    }) {
                        Ok(result) => {
                            assert_eq!(result?, 1);
                            assert_eq!(received, [b'b']);
                            break;
                        }
                        Err(_would_block) => continue,
                    }
                }

                Ok(())
            })
            .await
            .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?
        })
    }
}

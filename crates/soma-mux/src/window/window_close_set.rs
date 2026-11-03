use super::pane_close_slots::PaneCloseSlots;

/// Selected stream slots for a window's pane snapshots in pane-index order.
/// Contains keys and selections only; the lifecycle pass drops the selected streams in this order.
pub(super) struct WindowCloseSet {
    owners: Vec<PaneCloseSlots>,
}

impl WindowCloseSet {
    /// Takes ordered pane snapshots without closing streams; an empty set is valid.
    pub(super) fn new(owners: Vec<PaneCloseSlots>) -> Self {
        Self {
            owners,
        }
    }

    /// Transfers ordered pane snapshots; does not detach their streams itself.
    pub(super) fn into_owners(self) -> Vec<PaneCloseSlots> {
        self.owners
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::{self, Read};
    use std::os::fd::BorrowedFd;
    use std::pin::Pin;
    use std::rc::Rc;
    use std::task::{Context, Poll};

    use soma_resource::stream::Stream;
    use soma_runtime::stream::fd_stream::FdStream;
    use soma_test_harness::local_runtime;
    use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

    use super::*;
    use crate::test_fixtures::{MuxFixture, open_stream_pane, window_empty};
    use crate::window::pane_records::PaneRecords;
    use crate::window::pane_stream_facts::PaneStreamFacts;
    use crate::window::panes::Panes;
    use crate::window::windows::Windows;

    /// A real fd stream whose descriptor release is observed after the wrapped stream is dropped.
    struct ObservedStream {
        stream: Option<FdStream>,
        observe: Box<dyn Fn()>,
    }

    impl AsyncRead for ObservedStream {
        fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
            Pin::new(
                self.get_mut()
                    .stream
                    .as_mut()
                    .unwrap(),
            )
            .poll_read(cx, buf)
        }
    }

    impl AsyncWrite for ObservedStream {
        fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
            Pin::new(
                self.get_mut()
                    .stream
                    .as_mut()
                    .unwrap(),
            )
            .poll_write(cx, bytes)
        }

        fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(
                self.get_mut()
                    .stream
                    .as_mut()
                    .unwrap(),
            )
            .poll_flush(cx)
        }

        fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(
                self.get_mut()
                    .stream
                    .as_mut()
                    .unwrap(),
            )
            .poll_shutdown(cx)
        }
    }

    impl Stream for ObservedStream {
        fn fd(&self) -> Option<BorrowedFd<'_>> {
            self.stream
                .as_ref()
                .unwrap()
                .fd()
        }
    }

    impl Drop for ObservedStream {
        fn drop(&mut self) {
            drop(
                self.stream
                    .take(),
            );
            (self.observe)();
        }
    }

    /// Reversed, detached owners close in pane order and PTY-before-pipe order outside registry borrows;
    /// the first pane's pipe, which a window respawn keeps, stays open.
    #[test]
    fn window_close_drops_in_owner_then_slot_order_outside_registry_borrows() {
        local_runtime::run_local(|| async {
            // Given
            // Drop observers and the test share the fixture to check that all store borrows ended.
            // The kept pipe is explicitly closed below to break its observer's ownership cycle.
            let fixture = Rc::new(MuxFixture::bare());
            let mux = fixture.mux();
            let window = mux.with_registry_mut(|registry| {
                registry
                    .window_registry_mut()
                    .create_window(window_empty())
            });
            // The streams and this test share the drop log, so every synchronous close is observable.
            let log = Rc::new(RefCell::new(Vec::new()));
            let mut names = ["first PTY", "first pipe", "second PTY", "second pipe"].into_iter();
            let mut wrap = |stream| {
                let log = Rc::clone(&log);
                let fixture = Rc::clone(&fixture);
                let name = names
                    .next()
                    .unwrap();
                Box::new(ObservedStream {
                    stream: Some(stream),
                    observe: Box::new(move || {
                        fixture
                            .mux()
                            .with_registry_and_pane_process(|_, _| {});
                        log.borrow_mut()
                            .push(name);
                    }),
                }) as Box<dyn Stream>
            };
            let (first, first_peers) = open_stream_pane(mux, window, &mut wrap);
            let (second, second_peers) = open_stream_pane(mux, window, wrap);
            let mut peers = Vec::from(second_peers);
            peers.extend(first_peers);
            let close = mux.with_registry_and_pane_process_mut(|registry, processes| {
                let window_owner = registry
                    .window_mut(window)
                    .unwrap();
                window_owner.remove_pane_order(first);
                window_owner.remove_pane_order(second);
                window_owner.insert_pane_at(0, 0, second);
                window_owner.insert_pane_at(1, 1, first);
                let close = PaneRecords::new(registry).window_close_set(window, |key| {
                    processes
                        .streams()
                        .get(key)
                        .map_or_else(PaneStreamFacts::default, PaneStreamFacts::of)
                });
                for key in [first, second] {
                    registry.detach_pane_index(key);
                }
                close
            });
            // Before the lifecycle pass, every descriptor is still live.
            for peer in &mut peers {
                assert_eq!(
                    peer.read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::WouldBlock
                );
            }

            // When
            Windows::new(mux).finish_window_close_set(close);

            // Then: descriptors close synchronously in the captured order, without an I/O loop poll.
            assert_eq!(*log.borrow(), ["second PTY", "first PTY", "first pipe"]);
            for index in [0, 2, 3] {
                assert_eq!(
                    peers[index]
                        .read(&mut [0])
                        .unwrap(),
                    0
                );
            }
            assert_eq!(
                peers[1]
                    .read(&mut [0])
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::WouldBlock
            );
            mux.with_registry_and_pane_process(|registry, processes| {
                for key in [first, second] {
                    let pane = processes
                        .streams()
                        .get(key)
                        .unwrap();
                    assert!(
                        pane.pty()
                            .is_none()
                    );
                    assert_eq!(
                        pane.pipe()
                            .is_some(),
                        key == second,
                        "only the respawned pane keeps its pipe"
                    );
                    let owner = registry
                        .pane(key)
                        .unwrap();
                    assert_eq!(registry.pane_key_by_id(owner.id()), None);
                    assert_eq!(registry.pane_pins(key), Some(1));
                }
            });
            let remaining = mux.with_registry_and_pane_process(|registry, processes| {
                PaneCloseSlots::from_owner(
                    registry
                        .pane(second)
                        .unwrap(),
                    PaneStreamFacts::of(
                        processes
                            .streams()
                            .get(second)
                            .unwrap(),
                    ),
                )
            });
            Panes::finish_pane_close_set(mux, remaining);
            assert_eq!(
                peers[1]
                    .read(&mut [0])
                    .unwrap(),
                0
            );
        })
        .unwrap();
    }
}

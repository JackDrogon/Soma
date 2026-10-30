use super::ServerBorrow;
use crate::buffer::{BufferMutation, BufferNotice, BufferState};
use crate::config::options::OptionOwner;
use crate::events::{Notification, NotificationData};
use crate::kernel::error::Result;
use crate::mux::options::OptionView;
use crate::text::width::WidthTable;

/// Ordinary buffer mutations with synchronous notifications at each store visibility boundary.
#[derive(Clone, Copy)]
pub struct BufferUseCase<'a> {
    server: ServerBorrow<'a>,
}

impl<'a> BufferUseCase<'a> {
    /// Assembles a live buffer use case without borrowing storage or sampling options.
    pub fn new(server: ServerBorrow<'a>) -> Self {
        Self {
            server,
        }
    }

    /// Returns the paste buffer state through formatter inputs.
    pub fn buffers(self) -> &'a BufferState {
        self.server
            .formats()
            .buffers()
    }

    /// Returns the shared width table through formatter inputs.
    pub fn widths(self) -> &'a WidthTable {
        self.server
            .formats()
            .widths()
    }

    /// Binds the live global option view without sampling its values.
    pub fn options(self) -> OptionView<'a> {
        self.server
            .formats()
            .options(OptionOwner::Global)
    }

    /// Announces deletion while the expected buffer is indexed, then rechecks its identity before removal.
    pub fn free(&self, name: &[u8], order: u32) -> bool {
        let Some((deletion, notice)) = self
            .buffers()
            .prepare_free(name, order)
        else {
            return false;
        };
        self.fire(notice);
        self.buffers()
            .commit_free(deletion)
    }

    /// Samples the automatic limit once, only for nonempty data, and delivers each boundary synchronously.
    pub(crate) fn add(&self, prefix: Option<&[u8]>, data: Vec<u8>) {
        if data.is_empty() {
            return;
        }
        let limit = self
            .options()
            .number(b"buffer-limit") as u32;
        let mutation = self
            .buffers()
            .prepare_add(limit, prefix, data);
        self.apply(mutation)
            .expect("automatic insertion cannot fail");
    }

    /// Prepares named metadata before deletion, without reading the limit for named or empty data.
    pub fn set(&self, data: Vec<u8>, name: Option<&[u8]>) -> Result<()> {
        let limit = if name.is_none() && !data.is_empty() {
            self.options()
                .number(b"buffer-limit") as u32
        } else {
            0
        };
        let mutation = self
            .buffers()
            .prepare_set(limit, self.widths(), data, name)?;
        self.apply(mutation)
    }

    /// Deletes the destination at its old visibility point, then commits the checked source rename.
    pub fn rename(&self, old_name: &[u8], new_name: &[u8]) -> Result<()> {
        let mutation = self
            .buffers()
            .prepare_rename(self.widths(), old_name, new_name)?;
        self.apply(mutation)
    }

    /// Flushes each deletion before its commit, releasing store borrows across every synchronous sink.
    fn apply(&self, mutation: BufferMutation) -> Result<()> {
        for (name, order) in mutation.deletions() {
            self.free(name, *order);
        }
        for notice in self
            .buffers()
            .commit(mutation)?
        {
            self.fire(notice);
        }
        Ok(())
    }

    /// Converts an owned buffer fact to the existing synchronous event payload.
    fn fire(&self, notice: BufferNotice) {
        let (name, changed) = match notice {
            BufferNotice::Changed(name) => (name, true),
            BufferNotice::Deleted(name) => (name, false),
        };
        let mut payload = NotificationData::new();
        payload.set(b"paste_buffer", &name);
        let notification = if changed {
            Notification::PasteBufferChanged(payload)
        } else {
            Notification::PasteBufferDeleted(payload)
        };
        crate::server::event_dispatch::fire(self.server, notification);
    }
}

#[cfg(test)]
mod tests {
    use crate::server::test_support as S;

    /// A held use case neither reads options at assembly nor freezes the limit before each automatic add.
    #[test]
    fn assembly_does_not_borrow_options_and_add_reads_the_live_limit() {
        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        let mux = server.mux();
        let globals = mux.globals();
        let mut options = globals
            .global_options()
            .borrow_mut();
        let buffers = server.buffer_use_case();
        options.set_default(crate::config::options::OptionDef::find(b"buffer-limit").unwrap(), None);
        options.set_number(b"buffer-limit", 1);
        drop(options);
        buffers.add(None, b"first".to_vec());
        globals
            .global_options()
            .borrow_mut()
            .set_number(b"buffer-limit", 2);
        buffers.add(None, b"second".to_vec());
        let formats = server.formats();
        assert_eq!(
            formats
                .buffers()
                .buffers()
                .len(),
            2
        );
        globals
            .global_options()
            .borrow_mut()
            .set_number(b"buffer-limit", 1);
        buffers.add(None, b"third".to_vec());
        let stored = formats
            .buffers()
            .buffers();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].data(), b"third");
    }

    mod notifications {
        use super::S;
        use crate::buffer::BufferNotice;
        use crate::events::{Events, Notification, NotificationData};
        use crate::server::ServerBorrow;
        use crate::server::test_support::probe;
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        fn replace(server: ServerBorrow<'_>, name: &[u8], order: u32, data: Vec<u8>) -> bool {
            let buffers = server
                .formats()
                .buffers();
            let mutation = buffers.prepare_replace(name, order, data);
            let notices = buffers
                .commit(mutation)
                .unwrap();
            let changed = !notices.is_empty();
            for notice in notices {
                let BufferNotice::Changed(name) = notice else {
                    unreachable!()
                };
                let mut payload = NotificationData::new();
                payload.set(b"paste_buffer", &name);
                crate::server::event_dispatch::fire(server, Notification::PasteBufferChanged(payload));
            }
            changed
        }

        /// C paste.c:150,180,208 uses one limit snapshot and deletes visible automatic buffers oldest-first.
        #[test]
        fn real_eviction_keeps_its_limit_snapshot_and_notice_visibility() {
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let formats = server.formats();
            let limit = crate::config::options::OptionDef::find(b"buffer-limit").unwrap();
            let globals = server
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(limit, None);
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"buffer-limit", 4);
            server
                .buffer_use_case()
                .add(None, b"first".to_vec());
            server
                .buffer_use_case()
                .set(b"manual".to_vec(), Some(b"named"))
                .unwrap();
            server
                .buffer_use_case()
                .add(None, b"second".to_vec());
            server
                .buffer_use_case()
                .add(None, b"third".to_vec());
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"buffer-limit", 1);
            let seen = Rc::new(RefCell::new(Vec::new()));
            for event in [b"paste-buffer-deleted".as_slice(), b"paste-buffer-changed"] {
                let seen = Rc::clone(&seen);
                Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .add_sink(
                    event,
                    probe::sink(move |context| {
                        let name = context
                            .data()
                            .get(b"paste_buffer")
                            .unwrap();
                        let server = context.server();
                        let formats = server.formats();
                        let buffer = formats
                            .buffers()
                            .get(name)
                            .expect("notice sees its indexed buffer");
                        seen.borrow_mut()
                            .push((
                                event,
                                name.to_vec(),
                                buffer
                                    .data()
                                    .to_vec(),
                            ));
                        if event == b"paste-buffer-deleted" {
                            let mux = server.mux();
                            let globals = mux.globals();
                            globals
                                .global_options()
                                .borrow_mut()
                                .set_number(b"buffer-limit", 100);
                        }
                    }),
                );
            }

            server
                .buffer_use_case()
                .add(None, b"last".to_vec());

            assert_eq!(
                *seen.borrow(),
                [
                    (b"paste-buffer-deleted".as_slice(), b"buffer0".to_vec(), b"first".to_vec()),
                    (b"paste-buffer-deleted", b"buffer1".to_vec(), b"second".to_vec()),
                    (b"paste-buffer-deleted", b"buffer2".to_vec(), b"third".to_vec()),
                    (b"paste-buffer-changed", b"buffer3".to_vec(), b"last".to_vec()),
                ]
            );
            let buffers = formats
                .buffers()
                .buffers();
            let names: Vec<_> = buffers
                .iter()
                .map(|buffer| buffer.name())
                .collect();
            assert_eq!(names, [b"buffer3".as_slice(), b"named"]);
            let manual = formats
                .buffers()
                .get(b"named")
                .unwrap();
            assert_eq!(manual.data(), b"manual");
        }

        /// C paste.c:314,324,337 reserves set order before deletion sinks and preserves it during replace.
        #[test]
        fn named_set_reserves_order_before_reentry_and_replace_keeps_metadata() {
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let formats = server.formats();
            server
                .buffer_use_case()
                .set(b"old".to_vec(), Some(b"named"))
                .unwrap();
            let seen = Rc::new(RefCell::new(Vec::new()));
            for event in [b"paste-buffer-deleted".as_slice(), b"paste-buffer-changed"] {
                let seen = Rc::clone(&seen);
                Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .add_sink(
                    event,
                    probe::sink(move |context| {
                        let server = context.server();
                        let formats = server.formats();
                        let name = context
                            .data()
                            .get(b"paste_buffer")
                            .unwrap();
                        let buffer = formats
                            .buffers()
                            .get(name)
                            .unwrap();
                        seen.borrow_mut()
                            .push((
                                event,
                                name.to_vec(),
                                buffer.order(),
                                buffer
                                    .data()
                                    .to_vec(),
                            ));
                        if event == b"paste-buffer-deleted" {
                            server
                                .buffer_use_case()
                                .set(b"side".to_vec(), Some(b"during"))
                                .unwrap();
                        }
                    }),
                );
            }

            server
                .buffer_use_case()
                .set(b"new".to_vec(), Some(b"named"))
                .unwrap();
            let committed = formats
                .buffers()
                .get(b"named")
                .unwrap();
            assert!(replace(server, committed.name(), committed.order(), b"replaced".to_vec()));

            assert_eq!(
                *seen.borrow(),
                [
                    (b"paste-buffer-deleted".as_slice(), b"named".to_vec(), 0, b"old".to_vec()),
                    (b"paste-buffer-changed", b"during".to_vec(), 2, b"side".to_vec()),
                    (b"paste-buffer-changed", b"named".to_vec(), 1, b"new".to_vec()),
                    (b"paste-buffer-changed", b"named".to_vec(), 1, b"replaced".to_vec()),
                ]
            );
            let replaced = formats
                .buffers()
                .get(b"named")
                .unwrap();
            assert_eq!(replaced.order(), committed.order());
            assert_eq!(replaced.created(), committed.created());
            let buffers = formats
                .buffers()
                .buffers();
            let names: Vec<_> = buffers
                .iter()
                .map(|buffer| buffer.name())
                .collect();
            assert_eq!(names, [b"during".as_slice(), b"named"]);
        }

        /// C paste.c:175,180,285,289 skips limit reads for empty input and named set, even with config borrowed.
        #[test]
        fn empty_and_named_mutations_do_not_borrow_the_real_limit_store() {
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let formats = server.formats();
            let globals = server
                .mux()
                .globals();
            let _exclusive_options = globals
                .global_options()
                .borrow_mut();

            server
                .buffer_use_case()
                .add(None, Vec::new());
            server
                .buffer_use_case()
                .set(Vec::new(), None)
                .unwrap();
            server
                .buffer_use_case()
                .set(Vec::new(), Some(b"named"))
                .unwrap();
            server
                .buffer_use_case()
                .set(b"manual".to_vec(), Some(b"named"))
                .unwrap();

            let manual = formats
                .buffers()
                .get(b"named")
                .unwrap();
            assert_eq!(manual.order(), 0);
            assert_eq!(manual.data(), b"manual");
            assert!(
                formats
                    .buffers()
                    .get_top()
                    .is_none()
            );
        }

        #[test]
        fn deletion_can_read_the_old_buffer_identity_before_removal() {
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let formats = server.formats();
            server
                .buffer_use_case()
                .set(b"old\0\xff".to_vec(), Some(b"named"))
                .unwrap();
            let old = formats
                .buffers()
                .get(b"named")
                .unwrap();
            let seen = Rc::new(RefCell::new(Vec::new()));
            Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .add_sink(
                b"paste-buffer-deleted",
                probe::sink({
                    let seen = Rc::clone(&seen);
                    move |context| {
                        let name = context
                            .data()
                            .get(b"paste_buffer")
                            .unwrap();
                        let buffers = context
                            .server()
                            .formats()
                            .buffers();
                        let buffer = buffers
                            .get(name)
                            .unwrap();
                        assert!(!buffers.is_empty());
                        seen.borrow_mut()
                            .push((
                                buffer.order(),
                                buffer
                                    .data()
                                    .to_vec(),
                            ));
                    }
                }),
            );

            assert!(
                server
                    .buffer_use_case()
                    .free(old.name(), old.order())
            );

            assert_eq!(*seen.borrow(), [(old.order(), b"old\0\xff".to_vec())]);
            assert!(
                formats
                    .buffers()
                    .get(old.name())
                    .is_none()
            );
            assert!(
                formats
                    .buffers()
                    .is_empty()
            );
        }

        #[test]
        fn reentrant_replacement_survives_the_outer_stale_deletion() {
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let formats = server.formats();
            server
                .buffer_use_case()
                .set(b"old".to_vec(), Some(b"named"))
                .unwrap();
            let old = formats
                .buffers()
                .get(b"named")
                .unwrap();
            let replacing = Rc::new(Cell::new(false));
            let seen = Rc::new(RefCell::new(Vec::new()));
            Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .add_sink(
                b"paste-buffer-deleted",
                probe::sink({
                    let replacing = Rc::clone(&replacing);
                    let seen = Rc::clone(&seen);
                    move |context| {
                        let name = context
                            .data()
                            .get(b"paste_buffer")
                            .unwrap();
                        let server = context.server();
                        let formats = server.formats();
                        let buffer = formats
                            .buffers()
                            .get(name)
                            .unwrap();
                        seen.borrow_mut()
                            .push((
                                "deleted",
                                buffer
                                    .data()
                                    .to_vec(),
                            ));
                        if !replacing.replace(true) {
                            server
                                .buffer_use_case()
                                .set(b"fresh".to_vec(), Some(name))
                                .unwrap();
                        }
                    }
                }),
            );
            Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .add_sink(
                b"paste-buffer-changed",
                probe::sink({
                    let seen = Rc::clone(&seen);
                    move |context| {
                        let name = context
                            .data()
                            .get(b"paste_buffer")
                            .unwrap();
                        let formats = context
                            .server()
                            .formats();
                        let buffer = formats
                            .buffers()
                            .get(name)
                            .unwrap();
                        seen.borrow_mut()
                            .push((
                                "changed",
                                buffer
                                    .data()
                                    .to_vec(),
                            ));
                    }
                }),
            );

            assert!(
                !server
                    .buffer_use_case()
                    .free(old.name(), old.order())
            );
            assert!(
                !server
                    .buffer_use_case()
                    .free(old.name(), old.order())
            );
            assert!(!replace(server, old.name(), old.order(), b"stale".to_vec()));

            let fresh = formats
                .buffers()
                .get(old.name())
                .unwrap();
            assert_ne!(fresh.order(), old.order());
            assert_eq!(fresh.data(), b"fresh");
            assert_eq!(
                *seen.borrow(),
                [("deleted", b"old".to_vec()), ("deleted", b"old".to_vec()), ("changed", b"fresh".to_vec())]
            );
        }

        #[test]
        fn rename_deletes_destination_then_old_name_before_changing_new_name() {
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let formats = server.formats();
            server
                .buffer_use_case()
                .set(b"source".to_vec(), Some(b"old"))
                .unwrap();
            server
                .buffer_use_case()
                .set(b"destination".to_vec(), Some(b"new"))
                .unwrap();
            let old = formats
                .buffers()
                .get(b"old")
                .unwrap();
            let seen = Rc::new(RefCell::new(Vec::new()));
            for event in [b"paste-buffer-deleted".as_slice(), b"paste-buffer-changed"] {
                Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .add_sink(
                    event,
                    probe::sink({
                        let seen = Rc::clone(&seen);
                        move |context| {
                            let name = context
                                .data()
                                .get(b"paste_buffer")
                                .unwrap();
                            let buffers = context
                                .server()
                                .formats()
                                .buffers();
                            let source = buffers
                                .get(b"old")
                                .map(|buffer| {
                                    buffer
                                        .data()
                                        .to_vec()
                                });
                            let destination = buffers
                                .get(b"new")
                                .map(|buffer| {
                                    buffer
                                        .data()
                                        .to_vec()
                                });
                            seen.borrow_mut()
                                .push((event, name.to_vec(), source, destination));
                        }
                    }),
                );
            }

            server
                .buffer_use_case()
                .rename(b"old", b"new")
                .unwrap();

            assert_eq!(
                *seen.borrow(),
                [
                    (
                        b"paste-buffer-deleted".as_slice(),
                        b"new".to_vec(),
                        Some(b"source".to_vec()),
                        Some(b"destination".to_vec())
                    ),
                    (b"paste-buffer-deleted", b"old".to_vec(), None, Some(b"source".to_vec())),
                    (b"paste-buffer-changed", b"new".to_vec(), None, Some(b"source".to_vec())),
                ]
            );
            let renamed = formats
                .buffers()
                .get(b"new")
                .unwrap();
            assert_eq!(renamed.order(), old.order());
            assert_eq!(renamed.created(), old.created());
            assert_eq!(renamed.data(), old.data());
            assert!(
                formats
                    .buffers()
                    .get(b"old")
                    .is_none()
            );
        }
    }
}

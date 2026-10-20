use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::BTreeMap;

use bstr::BString;

use crate::kernel::error::{PasteBufferLookup, Result, ServerError};

use crate::platform::bytes::c_string_bytes;
use crate::platform::text_diagnostics::clean_name;
use crate::text::width::WidthTable;
use jiff::Timestamp;

use super::PasteBuffer;

/// Role-local buffer state; store borrows never span notification callbacks.
#[derive(Default)]
pub struct BufferState {
    store: RefCell<PasteStore>,
}

/// Owned names delivered by the caller at a mutation's original visibility boundary.
#[derive(Debug, PartialEq, Eq)]
pub enum BufferNotice {
    Changed(BString),
    Deleted(BString),
}

/// Expected identity removed only after its deletion notice has been delivered.
pub struct BufferDeletion {
    name: BString,
    order: u32,
}

/// Prepared mutation data; deletions are announced and committed individually before the final commit.
pub struct BufferMutation {
    deletions: Vec<(BString, u32)>,
    change: BufferChange,
}

/// Store-local commit choices, with metadata sampled at the original preparation point.
enum BufferChange {
    None,
    Add {
        prefix: BString,
        data: Vec<u8>,
    },
    Set(PasteBuffer),
    Rename {
        old_name: BString,
        new_name: BString,
        order: u32,
    },
    Replace {
        name: BString,
        order: u32,
        data: Vec<u8>,
    },
}

impl BufferMutation {
    /// Borrows the fixed oldest-first deletion candidates; each identity must be rechecked before notification.
    pub fn deletions(&self) -> &[(BString, u32)] {
        &self.deletions
    }
}

impl BufferState {
    /// Snapshots buffers in newest-first insertion order without retaining a borrow.
    pub fn buffers(&self) -> Vec<PasteBuffer> {
        self.with_store(|store| store.snapshots())
    }

    /// Looks up a C-string name and returns an owned snapshot.
    pub fn get(&self, name: &[u8]) -> Option<PasteBuffer> {
        self.with_store(|store| store.snapshot(c_string_bytes(name)))
    }

    /// Returns the newest automatic buffer, skipping manually named buffers.
    pub fn get_top(&self) -> Option<PasteBuffer> {
        self.with_store(|store| store.top())
    }

    /// Tests the order index without retaining a store borrow.
    pub fn is_empty(&self) -> bool {
        self.with_store(|store| {
            store
                .order
                .is_empty()
        })
    }

    /// Returns a deletion and its notice only for the expected indexed identity.
    /// Deliver the notice before `commit_free`, without holding any store borrow.
    pub fn prepare_free(&self, name: &[u8], expected_order: u32) -> Option<(BufferDeletion, BufferNotice)> {
        let exists = self.with_store(|store| {
            store
                .buffers
                .get(name)
                .is_some_and(|buffer| buffer.order() == expected_order)
        });
        if !exists {
            return None;
        }
        let name = BString::from(name);
        let notice = BufferNotice::Deleted(name.clone());
        Some((
            BufferDeletion {
                name,
                order: expected_order,
            },
            notice,
        ))
    }

    /// Removes the prepared identity, leaving a reentrant replacement untouched.
    pub fn commit_free(&self, deletion: BufferDeletion) -> bool {
        self.with_store(|store| {
            store
                .remove(&deletion.name, deletion.order)
                .is_some()
        })
    }

    /// Plans oldest-first evictions using the caller's single limit snapshot.
    /// Automatic naming and metadata remain deferred until after deletion callbacks.
    pub fn prepare_add(&self, limit: u32, prefix: Option<&[u8]>, data: Vec<u8>) -> BufferMutation {
        let prefix = match prefix {
            Some(prefix) => c_string_bytes(prefix),
            None => b"buffer",
        };
        let (deletions, change) = if data.is_empty() {
            (Vec::new(), BufferChange::None)
        } else {
            let deletions = self.with_store(|store| store.oldest_automatic(limit));
            (
                deletions,
                BufferChange::Add {
                    prefix: prefix.into(),
                    data,
                },
            )
        };
        BufferMutation {
            deletions,
            change,
        }
    }

    /// Commits an automatic buffer immediately and returns oldest-first deletions followed by its change.
    /// No callbacks run during eviction; parsing callers deliver the owned names at batch end.
    /// Empty data is ignored. Naming, indexing and limit policy are shared with the synchronous path.
    #[must_use]
    pub fn add_deferred(&self, limit: u32, data: Vec<u8>) -> Vec<BufferNotice> {
        let mutation = self.prepare_add(limit, None, data);
        let mut notices = Vec::new();
        for (name, order) in mutation.deletions() {
            if let Some((deletion, notice)) = self.prepare_free(name, *order) {
                self.commit_free(deletion);
                notices.push(notice);
            }
        }
        notices.extend(
            self.commit(mutation)
                .expect("automatic insertion cannot fail"),
        );
        notices
    }

    /// Validates C-string names and snapshots the source and optional destination identities.
    /// An unchanged name is a no-op; the source is checked again after destination deletion.
    pub fn prepare_rename(
        &self,
        widths: &WidthTable,
        old_name: &[u8],
        new_name: &[u8],
    ) -> Result<BufferMutation> {
        let old_name = c_string_bytes(old_name);
        let new_name = c_string_bytes(new_name);
        if old_name.is_empty() {
            return Err(ServerError::PasteBufferMissing {
                lookup: PasteBufferLookup::Top,
            }
            .into());
        }
        if new_name.is_empty() {
            return Err(ServerError::PasteBufferNewNameEmpty.into());
        }
        let Some(cleaned_name) = clean_name(widths, new_name, false) else {
            return Err(ServerError::PasteBufferNameInvalid {
                name: BString::from(new_name),
            }
            .into());
        };
        let Some(old) = self.with_store(|store| store.snapshot(old_name)) else {
            return Err(ServerError::PasteBufferMissing {
                lookup: PasteBufferLookup::Named(BString::from(old_name)),
            }
            .into());
        };
        if old.name() == cleaned_name {
            return Ok(BufferMutation {
                deletions: Vec::new(),
                change: BufferChange::None,
            });
        }
        let deletions = self.with_store(|store| store.identity(&cleaned_name));
        Ok(BufferMutation {
            deletions,
            change: BufferChange::Rename {
                old_name: old_name.into(),
                new_name: cleaned_name,
                order: old.order(),
            },
        })
    }

    /// Prepares automatic or named data, reserving named metadata before any deletion callback.
    /// The limit is used only for nonempty unnamed data; callers must not sample it on other paths.
    pub fn prepare_set(
        &self,
        limit: u32,
        widths: &WidthTable,
        data: Vec<u8>,
        name: Option<&[u8]>,
    ) -> Result<BufferMutation> {
        if data.is_empty() {
            return Ok(self.prepare_add(limit, None, data));
        }
        let Some(name) = name.map(c_string_bytes) else {
            return Ok(self.prepare_add(limit, None, data));
        };
        if name.is_empty() {
            return Err(ServerError::PasteBufferNameEmpty.into());
        }
        let Some(cleaned_name) = clean_name(widths, name, false) else {
            return Err(ServerError::PasteBufferNameInvalid {
                name: BString::from(name),
            }
            .into());
        };
        let buffer = self.with_store(|store| {
            PasteBuffer::new(data, cleaned_name.clone(), created_now(), false, store.next_order())
        });
        let deletions = self.with_store(|store| store.identity(&cleaned_name));
        Ok(BufferMutation {
            deletions,
            change: BufferChange::Set(buffer),
        })
    }

    /// Owns replacement data and its expected identity without changing metadata.
    pub fn prepare_replace(&self, name: &[u8], expected_order: u32, data: Vec<u8>) -> BufferMutation {
        BufferMutation {
            deletions: Vec::new(),
            change: BufferChange::Replace {
                name: name.into(),
                order: expected_order,
                data,
            },
        }
    }

    /// Commits after all prepared deletions and returns notices in their original order.
    /// A stale rename source is an error; a stale replacement is silent.
    pub fn commit(&self, mutation: BufferMutation) -> Result<Vec<BufferNotice>> {
        let mut store = self
            .store
            .borrow_mut();
        let name = match mutation.change {
            BufferChange::None => return Ok(Vec::new()),
            BufferChange::Add {
                prefix,
                data,
            } => store.insert_automatic(&prefix, data),
            BufferChange::Set(buffer) => {
                let name = buffer
                    .name()
                    .to_owned();
                store.insert(buffer);
                name
            }
            BufferChange::Rename {
                old_name,
                new_name,
                order,
            } => {
                if !store.rename(&old_name, new_name.clone(), order) {
                    return Err(ServerError::PasteBufferMissing {
                        lookup: PasteBufferLookup::Named(old_name),
                    }
                    .into());
                }
                return Ok(vec![BufferNotice::Deleted(old_name), BufferNotice::Changed(new_name)]);
            }
            BufferChange::Replace {
                name,
                order,
                data,
            } => {
                if !store.replace(&name, order, data) {
                    return Ok(Vec::new());
                }
                name
            }
        };
        Ok(vec![BufferNotice::Changed(name)])
    }

    /// Runs one short operation with the original exclusive store borrow.
    fn with_store<R>(&self, use_store: impl FnOnce(&mut PasteStore) -> R) -> R {
        use_store(
            &mut self
                .store
                .borrow_mut(),
        )
    }
}

/// Role-local owner of paste buffers and their newest-first order index.
/// Replaces `paste.c`'s name/time trees and serial counters; automatic buffers
/// alone count toward the eviction limit. Notifications are fired outside its borrow.
#[derive(Default)]
struct PasteStore {
    next_index: u32,
    next_order: u32,
    automatic_count: u32,
    buffers: BTreeMap<BString, Box<PasteBuffer>>,
    order: BTreeMap<Reverse<u32>, BString>,
}

impl PasteStore {
    /// Captures the optional named deletion candidate without cloning its contents.
    fn identity(&self, name: &[u8]) -> Vec<(BString, u32)> {
        match self
            .buffers
            .get(name)
        {
            Some(buffer) => vec![(
                buffer
                    .name()
                    .to_owned(),
                buffer.order(),
            )],
            None => Vec::new(),
        }
    }

    /// Installs one automatic buffer after eviction; both delivery paths share its metadata and indexes.
    fn insert_automatic(&mut self, prefix: &[u8], data: Vec<u8>) -> BString {
        let name = self.next_automatic_name(prefix);
        let order = self.next_order();
        self.automatic_count += 1;
        let buffer = PasteBuffer::new(data, name.clone(), created_now(), true, order);
        self.insert(buffer);
        name
    }

    /// Clones the named buffer, or returns `None` when it is no longer indexed.
    fn snapshot(&self, name: &[u8]) -> Option<PasteBuffer> {
        self.buffers
            .get(name)
            .map(|buffer| (**buffer).clone())
    }

    /// Port of `paste_get_top()`: clones the newest automatic buffer, skipping manual ones.
    /// Returns `None` when no indexed automatic buffer remains.
    fn top(&self) -> Option<PasteBuffer> {
        self.order
            .values()
            .find_map(|name| {
                let buffer = self
                    .buffers
                    .get(name.as_slice())?;
                buffer
                    .automatic()
                    .then(|| (**buffer).clone())
            })
    }

    /// Clones the indexed buffers in `paste_walk()` order, newest serial first.
    /// The owned result remains usable after the store borrow ends.
    fn snapshots(&self) -> Vec<PasteBuffer> {
        self.order
            .values()
            .filter_map(|name| self.snapshot(name))
            .collect()
    }

    /// Commits a prepared buffer to the name and order indexes without firing events.
    /// An existing name is left untouched; the caller accounts for automatic buffers.
    fn insert(&mut self, buffer: PasteBuffer) {
        let name = buffer
            .name()
            .to_owned();
        let order = buffer.order();
        if self
            .buffers
            .contains_key(name.as_slice())
        {
            return;
        }
        self.buffers
            .insert(name.clone(), Box::new(buffer));
        self.order
            .entry(Reverse(order))
            .or_insert(name);
    }

    /// Removes both indexes and decrements the automatic count only for the expected serial.
    /// Returns the removed owner, or `None` for a missing name or stale snapshot;
    /// notifications stay outside this store mutation.
    fn remove(&mut self, name: &[u8], expected_order: u32) -> Option<Box<PasteBuffer>> {
        let buffer = self
            .buffers
            .get(name)?;
        if buffer.order() != expected_order {
            return None;
        }
        let buffer = self
            .buffers
            .remove(name)?;
        self.order
            .remove(&Reverse(buffer.order()));
        if buffer.automatic() {
            self.automatic_count -= 1;
        }
        Some(buffer)
    }

    /// Plans `paste_add()`'s oldest-first automatic evictions to make room below `limit`.
    /// Manual buffers are skipped; owned name/serial pairs allow callbacks outside the borrow.
    fn oldest_automatic(&self, limit: u32) -> Vec<(BString, u32)> {
        let mut automatic_count = self.automatic_count;
        let mut remove = Vec::new();
        for name in self
            .order
            .values()
            .rev()
        {
            if automatic_count < limit {
                break;
            }
            let Some(buffer) = self
                .buffers
                .get(name.as_slice())
            else {
                continue;
            };
            if buffer.automatic() {
                remove.push((name.clone(), buffer.order()));
                automatic_count -= 1;
            }
        }
        remove
    }

    /// Advances `paste_add()`'s wrapping name serial until `prefix` plus the serial is unused.
    /// The prefix has already been truncated at its first NUL by the caller.
    fn next_automatic_name(&mut self, prefix: &[u8]) -> BString {
        loop {
            let mut name = prefix.to_vec();
            name.extend_from_slice(
                self.next_index
                    .to_string()
                    .as_bytes(),
            );
            // The serial is deliberately modular, matching tmux's u_int counter.
            self.next_index = self
                .next_index
                .wrapping_add(1);
            if !self
                .buffers
                .contains_key(name.as_slice())
            {
                return name.into();
            }
        }
    }

    /// Reserves the insertion serial used by `paste_add()` and `paste_set()`.
    /// The counter wraps like tmux's unsigned serial; no buffer is inserted here.
    fn next_order(&mut self) -> u32 {
        let order = self.next_order;
        // The serial is deliberately modular, matching tmux's u_int counter.
        self.next_order = self
            .next_order
            .wrapping_add(1);
        order
    }

    /// Commits `paste_rename()`'s index change and converts an automatic buffer to manual.
    /// The caller has cleaned and freed the destination name. Returns false for a
    /// missing or replaced source; success preserves its serial and fires no events here.
    fn rename(&mut self, old_name: &[u8], new_name: BString, expected_order: u32) -> bool {
        let Some(mut buffer) = self.remove(old_name, expected_order) else {
            return false;
        };
        buffer.set_automatic(false);
        buffer.set_name(new_name);
        self.insert(*buffer);
        true
    }

    /// Commits `paste_replace()`'s data change without changing the buffer's metadata.
    /// Returns false for a missing name or mismatched serial; notification belongs to the caller.
    fn replace(&mut self, name: &[u8], expected_order: u32, data: Vec<u8>) -> bool {
        let Some(buffer) = self
            .buffers
            .get_mut(name)
        else {
            return false;
        };
        if buffer.order() != expected_order {
            return false;
        }
        buffer.set_data(data);
        true
    }
}

fn created_now() -> i64 {
    Timestamp::now().as_second()
}

#[cfg(test)]
mod tests {
    use super::{PasteBuffer, PasteStore, Timestamp, created_now};
    use bstr::BString;

    mod notifications {
        use crate::app::core::CoreState;
        use crate::buffer::BufferNotice;
        use crate::events::probe;
        use crate::events::{Events, Notification, NotificationData};
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        fn replace(core: &CoreState, name: &[u8], order: u32, data: Vec<u8>) -> bool {
            let buffers = core
                .format_borrow()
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
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::PasteBufferChanged(payload),
                );
            }
            changed
        }

        /// C paste.c:150,180,208 uses one limit snapshot and deletes visible automatic buffers oldest-first.
        #[test]
        fn real_eviction_keeps_its_limit_snapshot_and_notice_visibility() {
            let core = crate::app::core::test_support::test_core();
            let server = core.server_borrow();
            let formats = core.format_borrow();
            let limit = crate::config::options::OptionDef::find(b"buffer-limit").unwrap();
            let globals = core
                .mux_borrow()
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
                    core.events_borrow()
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
            let core = crate::app::core::test_support::test_core();
            let server = core.server_borrow();
            let formats = core.format_borrow();
            server
                .buffer_use_case()
                .set(b"old".to_vec(), Some(b"named"))
                .unwrap();
            let seen = Rc::new(RefCell::new(Vec::new()));
            for event in [b"paste-buffer-deleted".as_slice(), b"paste-buffer-changed"] {
                let seen = Rc::clone(&seen);
                Events::new(
                    core.events_borrow()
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
            assert!(replace(&core, committed.name(), committed.order(), b"replaced".to_vec()));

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
            let core = crate::app::core::test_support::test_core();
            let server = core.server_borrow();
            let formats = core.format_borrow();
            let globals = core
                .mux_borrow()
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
            let core = crate::app::core::test_support::test_core();
            let server = core.server_borrow();
            let formats = core.format_borrow();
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
                core.events_borrow()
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
            let core = crate::app::core::test_support::test_core();
            let server = core.server_borrow();
            let formats = core.format_borrow();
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
                core.events_borrow()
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
                core.events_borrow()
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
            assert!(!replace(&core, old.name(), old.order(), b"stale".to_vec()));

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
            let core = crate::app::core::test_support::test_core();
            let server = core.server_borrow();
            let formats = core.format_borrow();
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
                    core.events_borrow()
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

    mod errors {
        use crate::kernel::error::Message;

        /// Given missing buffers and C-string input, when renaming, then lookup wording and NUL truncation stay intact.
        #[test]
        fn lookup_messages_keep_bytes() {
            let core = crate::app::core::test_support::test_core();
            let formats = core.format_borrow();
            for (old_name, expected) in [
                (b"".as_slice(), b"no buffer".as_slice()),
                (b"missing-\xff", b"no buffer missing-\xff"),
                (b"missing\0suffix", b"no buffer missing"),
            ] {
                let result = formats
                    .buffers()
                    .prepare_rename(
                        core.mux_borrow()
                            .widths(),
                        old_name,
                        b"new",
                    );
                let error = result
                    .err()
                    .unwrap();
                assert_eq!(
                    error
                        .message()
                        .as_slice(),
                    expected
                );
            }
            assert!(
                formats
                    .buffers()
                    .prepare_set(
                        0,
                        core.mux_borrow()
                            .widths(),
                        Vec::new(),
                        Some(b"")
                    )
                    .is_ok()
            );
            assert!(
                formats
                    .buffers()
                    .is_empty()
            );
        }
    }

    mod mutations {
        use super::super::{BufferNotice, BufferState};

        /// The explicit limit plans only automatic eviction; empty and named mutations ignore it.
        #[test]
        fn prepared_limit_and_notice_data_preserve_eviction_policy() {
            let core = crate::app::core::test_support::test_core();
            let buffers = BufferState::default();
            let mux = core.mux_borrow();
            let manual = buffers
                .prepare_set(0, mux.widths(), b"manual".to_vec(), Some(b"named"))
                .unwrap();
            assert!(
                manual
                    .deletions()
                    .is_empty()
            );
            assert_eq!(
                buffers
                    .commit(manual)
                    .unwrap(),
                [BufferNotice::Changed("named".into())]
            );
            assert!(
                buffers
                    .add_deferred(0, Vec::new())
                    .is_empty()
            );
            let empty = buffers
                .prepare_set(0, mux.widths(), Vec::new(), None)
                .unwrap();
            assert!(
                buffers
                    .commit(empty)
                    .unwrap()
                    .is_empty()
            );
            assert!(
                buffers
                    .prepare_set(0, mux.widths(), b"invalid".to_vec(), Some(b""))
                    .is_err()
            );
            assert_eq!(buffers.add_deferred(2, b"first".to_vec()), [BufferNotice::Changed("buffer0".into())]);
            assert_eq!(buffers.add_deferred(2, b"second".to_vec()), [BufferNotice::Changed("buffer1".into())]);

            let mutation = buffers.prepare_add(1, None, b"third".to_vec());
            assert_eq!(mutation.deletions(), [("buffer0".into(), 1), ("buffer1".into(), 2)]);
            let mut notices = Vec::new();
            for (name, order) in mutation.deletions() {
                let (deletion, notice) = buffers
                    .prepare_free(name, *order)
                    .unwrap();
                assert_eq!(
                    buffers
                        .get(name)
                        .unwrap()
                        .order(),
                    *order
                );
                notices.push(notice);
                assert!(buffers.commit_free(deletion));
            }
            notices.extend(
                buffers
                    .commit(mutation)
                    .unwrap(),
            );
            assert_eq!(
                notices,
                [
                    BufferNotice::Deleted("buffer0".into()),
                    BufferNotice::Deleted("buffer1".into()),
                    BufferNotice::Changed("buffer2".into()),
                ]
            );
            assert!(
                buffers
                    .get(b"buffer0")
                    .is_none()
            );
            assert!(
                buffers
                    .get(b"buffer1")
                    .is_none()
            );
            assert_eq!(
                buffers
                    .get_top()
                    .unwrap()
                    .data(),
                b"third"
            );
            assert_eq!(
                buffers
                    .get(b"named")
                    .unwrap()
                    .data(),
                b"manual"
            );
        }

        /// A source replaced between prepare and commit is not renamed and produces no committed notices.
        #[test]
        fn rename_rechecks_the_source_after_destination_deletion() {
            let widths = crate::text::width::WidthTable::default();
            let buffers = BufferState::default();
            for name in [b"old".as_slice(), b"new"] {
                let mutation = buffers
                    .prepare_set(0, &widths, name.to_vec(), Some(name))
                    .unwrap();
                let _ = buffers
                    .commit(mutation)
                    .unwrap();
            }
            let rename = buffers
                .prepare_rename(&widths, b"old", b"new")
                .unwrap();
            let old = buffers
                .get(b"old")
                .unwrap();
            let (deletion, _) = buffers
                .prepare_free(old.name(), old.order())
                .unwrap();
            assert!(buffers.commit_free(deletion));
            let replacement = buffers
                .prepare_set(0, &widths, b"fresh".to_vec(), Some(b"old"))
                .unwrap();
            let _ = buffers
                .commit(replacement)
                .unwrap();
            for (name, order) in rename.deletions() {
                let (deletion, notice) = buffers
                    .prepare_free(name, *order)
                    .unwrap();
                assert_eq!(notice, BufferNotice::Deleted("new".into()));
                assert!(buffers.commit_free(deletion));
            }
            assert!(
                buffers
                    .commit(rename)
                    .is_err()
            );
            assert_eq!(
                buffers
                    .get(b"old")
                    .unwrap()
                    .data(),
                b"fresh"
            );
            assert!(
                buffers
                    .get(b"new")
                    .is_none()
            );
        }
    }

    mod clock {
        use super::{Timestamp, created_now};

        /// Given the wall clock, when a paste timestamp is created, then it retains whole epoch seconds.
        #[test]
        fn creation_time_uses_wall_clock_seconds() {
            // Given
            let before = Timestamp::now().as_second();
            // When
            let sampled = created_now();
            let after = Timestamp::now().as_second();
            // Then
            assert!((before..=after).contains(&sampled), "timestamp {sampled} outside {before}..={after}");
        }
    }

    mod store {
        use super::{BString, PasteBuffer, PasteStore};

        fn buffer(name: &[u8], order: u32, automatic: bool) -> PasteBuffer {
            PasteBuffer::new(vec![order as u8], name.into(), 0, automatic, order)
        }

        #[test]
        fn snapshots_follow_newest_first_order_without_storing_pointers() {
            let mut store = PasteStore::default();
            store.insert(buffer(b"older", 4, false));
            store.insert(buffer(b"newer", 9, false));

            let names: Vec<_> = store
                .snapshots()
                .into_iter()
                .map(|buffer| BString::from(buffer.name()))
                .collect();
            assert_eq!(names, [BString::from("newer"), BString::from("older")]);
        }

        #[test]
        fn automatic_names_skip_existing_buffers_and_keep_the_serial_rule() {
            let mut store = PasteStore::default();
            store.insert(buffer(b"buffer0", 0, false));

            assert_eq!(store.next_automatic_name(b"buffer"), BString::from("buffer1"));
            assert_eq!(store.next_index, 2);
        }

        #[test]
        fn limit_evicts_the_oldest_automatic_buffer_only() {
            let mut store = PasteStore::default();
            store.insert(buffer(b"old-auto", 0, true));
            store.insert(buffer(b"manual", 1, false));
            store.insert(buffer(b"new-auto", 2, true));
            store.automatic_count = 2;

            assert_eq!(store.oldest_automatic(2), [(BString::from("old-auto"), 0)]);
        }

        #[test]
        fn rename_preserves_order_and_makes_an_automatic_buffer_manual() {
            let mut store = PasteStore::default();
            store.insert(buffer(b"buffer0", 7, true));
            store.automatic_count = 1;

            assert!(store.rename(b"buffer0", BString::from("named"), 7));
            assert_eq!(store.automatic_count, 0);
            let renamed = store
                .snapshot(b"named")
                .unwrap();
            assert_eq!(renamed.order(), 7);
            assert!(!renamed.automatic());
            assert!(
                store
                    .snapshot(b"buffer0")
                    .is_none()
            );
        }

        #[test]
        fn replace_rejects_a_stale_identity() {
            let mut store = PasteStore::default();
            store.insert(buffer(b"named", 3, false));

            assert!(!store.replace(b"named", 2, b"stale".to_vec()));
            assert_eq!(
                store
                    .snapshot(b"named")
                    .unwrap()
                    .data(),
                &[3]
            );
            assert!(store.replace(b"named", 3, b"fresh".to_vec()));
            assert_eq!(
                store
                    .snapshot(b"named")
                    .unwrap()
                    .data(),
                b"fresh"
            );
        }
    }
}

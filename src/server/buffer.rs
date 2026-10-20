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
    /// A held use case neither reads options at assembly nor freezes the limit before each automatic add.
    #[test]
    fn assembly_does_not_borrow_options_and_add_reads_the_live_limit() {
        let core = crate::app::core::test_support::test_core();
        let mux = core.mux_borrow();
        let globals = mux.globals();
        let mut options = globals
            .global_options()
            .borrow_mut();
        let buffers = core
            .server_borrow()
            .buffer_use_case();
        options.set_default(crate::config::options::OptionDef::find(b"buffer-limit").unwrap(), None);
        options.set_number(b"buffer-limit", 1);
        drop(options);
        buffers.add(None, b"first".to_vec());
        globals
            .global_options()
            .borrow_mut()
            .set_number(b"buffer-limit", 2);
        buffers.add(None, b"second".to_vec());
        let formats = core.format_borrow();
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
}

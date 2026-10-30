//! Role-owned file-transfer storage and scoped stream indexes.

use std::collections::BTreeMap;

use crate::client::file::ClientFile;
use crate::kernel::model_key::{ClientFileKey, ClientKey};
use crate::kernel::slots::SlotMap;

/// Namespace for file stream indexes: one client or the role's own transfers.
/// Non-owning scope keys keep equal stream numbers for different owners distinct;
/// a client key here does not acquire a keep-alive pin.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum FileScope {
    Client(ClientKey),
    Role,
}

/// Owns file transfers and their scoped stream-number indexes for one role.
#[derive(Default)]
pub struct ClientFileRegistry {
    client_files: SlotMap<ClientFileKey, ClientFile>,
    client_file_index: BTreeMap<(FileScope, i32), ClientFileKey>,
}

impl ClientFileRegistry {
    /// Atomically owns a file-transfer state and indexes its scoped stream number.
    /// An occupied stream returns the untouched value boxed in `Err` with no mutation;
    /// success transfers ownership but does not perform file I/O or invoke callbacks.
    pub(crate) fn try_insert_client_file(
        &mut self,
        scope: FileScope,
        stream: i32,
        value: ClientFile,
    ) -> std::result::Result<ClientFileKey, Box<ClientFile>> {
        if self
            .client_file_index
            .contains_key(&(scope, stream))
        {
            return Err(Box::new(value));
        }
        let key = self
            .client_files
            .insert(value);
        self.client_file_index
            .insert((scope, stream), key);
        Ok(key)
    }

    /// Borrows file-transfer storage, or `None` for a stale/removed key.
    pub(crate) fn client_file(&self, key: ClientFileKey) -> Option<&ClientFile> {
        self.client_files
            .get(key)
    }

    /// Exclusively borrows file-transfer storage; stale or removed keys yield `None`.
    pub(crate) fn client_file_mut(&mut self, key: ClientFileKey) -> Option<&mut ClientFile> {
        self.client_files
            .get_mut(key)
    }

    /// Resolves an indexed stream within its owner scope, or `None` when no transfer owns it.
    pub(crate) fn client_file_key(&self, scope: FileScope, stream: i32) -> Option<ClientFileKey> {
        self.client_file_index
            .get(&(scope, stream))
            .copied()
    }

    /// Iterates indexed file transfers in stream-number order within the requested scope.
    pub(crate) fn client_file_keys(&self, scope: FileScope) -> impl Iterator<Item = ClientFileKey> + '_ {
        self.client_file_index
            .iter()
            .filter(move |((entry_scope, _), _)| *entry_scope == scope)
            .map(|(_, key)| *key)
    }

    /// Iterates all retained file-transfer keys in slot-storage order, independent of stream indexes.
    pub fn client_file_keys_all(&self) -> impl Iterator<Item = ClientFileKey> + '_ {
        self.client_files
            .keys()
    }

    /// Detaches the owner and its index before returning the value.
    /// Callbacks and `Drop` must run only after this method returns.
    /// Stale or removed keys return `None`; no file I/O is performed here.
    pub(crate) fn remove_client_file(&mut self, key: ClientFileKey) -> Option<ClientFile> {
        let value = self
            .client_files
            .remove(key)?;
        self.client_file_index
            .retain(|_, indexed_key| *indexed_key != key);
        Some(value)
    }
}

/// Test hook other contexts' tests use; the module-private file type stays unnamed in its signature.
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_hooks {
    use super::ClientFileRegistry;
    use crate::kernel::model_key::ClientFileKey;

    /// `ClientFileRegistry::remove_client_file`: the removed owner, to drop after the registry borrow.
    pub fn remove_client_file(
        registry: &mut ClientFileRegistry,
        key: ClientFileKey,
    ) -> Option<impl Sized + use<>> {
        registry.remove_client_file(key)
    }
}

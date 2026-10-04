use crate::command::cmd::CmdList;
use crate::config::options::{OptionEntry, OptionStore};
use bstr::BString;
use std::rc::Rc;

/// A shared parsed command or raw bytes that must be parsed after the option borrow ends.
pub(super) type HookAction = Result<Rc<CmdList>, BString>;

/// A hook entry borrowed only while its commands are snapshotted, never during execution.
pub(super) struct HookActions<'a> {
    option: &'a mut OptionEntry,
}

impl<'a> HookActions<'a> {
    /// Borrows the entry whose firing counter and commands belong to this hook.
    pub(super) fn new(option: &'a mut OptionEntry) -> Self {
        Self {
            option,
        }
    }

    /// Selects a hook defined in this store, without walking parent stores.
    pub(super) fn from_store(options: &'a mut OptionStore, name: &[u8]) -> Option<Self> {
        Some(Self::new(options.get_only_mut(name)?))
    }

    /// Records one fire and snapshots actions in option-array order.
    pub(super) fn collect(
        &mut self,
        core: &crate::app::core::CoreState,
        name: &[u8],
        expand: bool,
    ) -> Vec<HookAction> {
        self.option
            .hook_fired(core);
        if name.first() == Some(&b'@') {
            return vec![Err(self
                .option
                .to_bytes(core.utf8(), None, false))];
        }

        let mut actions = Vec::with_capacity(
            self.option
                .array_items()
                .count(),
        );
        for item in self
            .option
            .array_items()
        {
            if expand {
                actions.push(Err(item.string()));
            } else if let Some(command) = item.command() {
                actions.push(Ok(command));
            }
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::options::OptionDef;

    mod array_order {
        use super::*;

        /// Given sparse hook entries inserted out of order, when collected,
        /// then command lists are shared in array order and survive replacement.
        #[test]
        fn commands_share_lists_in_array_order_after_replacement() {
            // Given
            let _core = crate::app::core::test_support::test_core();
            let mut options = OptionStore::new(None);
            let definition = OptionDef::find(b"alert-bell").unwrap();
            let option = options.entry_or_insert(definition);
            option
                .array_set(&_core, b"2", b"display-message second", false)
                .unwrap();
            option
                .array_set(&_core, b"0", b"display-message first", false)
                .unwrap();
            let first_item = option
                .array_item(b"0")
                .unwrap();
            let first = first_item
                .command()
                .unwrap();
            let second_item = option
                .array_item(b"2")
                .unwrap();
            let second = second_item
                .command()
                .unwrap();

            // When
            let actions = HookActions::new(option).collect(&_core, b"alert-bell", false);
            option
                .array_set(&_core, b"0", b"display-message replaced", false)
                .unwrap();

            // Then
            assert_eq!(actions.len(), 2);
            assert!(
                Rc::ptr_eq(
                    actions[0]
                        .as_ref()
                        .unwrap(),
                    &first
                ),
                "first command was copied"
            );
            assert!(
                Rc::ptr_eq(
                    actions[1]
                        .as_ref()
                        .unwrap(),
                    &second
                ),
                "second command was copied"
            );
            assert_eq!(option.fire_count(), 1);
            assert_eq!(
                actions[0]
                    .as_ref()
                    .unwrap()
                    .print(crate::command::cmd::CmdListPrint::empty()),
                b"display-message first"
            );
        }
    }

    mod raw_user_hooks {
        use super::*;

        /// Given non-UTF-8 user hook bytes, when collected, then they remain raw
        /// and increment the hook's fire counter once.
        #[test]
        fn user_hook_keeps_raw_bytes_and_marks_one_fire() {
            // Given
            let _core = crate::app::core::test_support::test_core();
            let mut options = OptionStore::new(None);
            let option = options.set_string(b"@raw-hook", b"display-message \xff", false);

            // When
            let actions = HookActions::new(option).collect(&_core, b"@raw-hook", false);

            // Then
            assert_eq!(actions.len(), 1);
            let Err(value) = &actions[0] else {
                panic!("user hooks are collected as raw command bytes")
            };
            assert_eq!(value.as_slice(), b"display-message \xff");
            assert_eq!(option.fire_count(), 1);
        }
    }
}

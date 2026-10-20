use super::ModeTree;
use crate::kernel::model_key::{TreeContinuationId, TreeContinuationKey};
use crate::kernel::owners::Owners;
use std::cell::RefCell;

/// Retains the original exact-mode share until its queue work executes or is cancelled.
#[derive(Default)]
pub struct TreeContinuations {
    trees: RefCell<Owners<TreeContinuationId, ModeTree>>,
}

impl TreeContinuations {
    /// Registers the owned share without weakening its exact mode-instance identity.
    pub fn insert(&self, tree: ModeTree) -> TreeContinuationKey {
        let id = self
            .trees
            .borrow_mut()
            .insert(Box::new(tree));
        TreeContinuationKey::new(id)
    }

    /// Transfers the share outside the repository borrow for dispatch or explicit cancellation.
    pub fn take(&self, token: TreeContinuationKey) -> ModeTree {
        let tree = self
            .trees
            .borrow_mut()
            .remove(token.into_inner())
            .expect("tree continuation is registered");
        *tree
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn consumed_records_retire_their_identity_and_release_the_exact_share() {
        let owners = TreeContinuations::default();
        let tree = super::super::test_support::tree();
        let share = super::super::test_support::lifetime(&tree);
        let token = owners.insert(tree);
        let old_id = owners
            .trees
            .borrow()
            .keys()
            .next()
            .unwrap();
        assert_eq!(
            owners
                .trees
                .borrow()
                .keys()
                .count(),
            1
        );
        let tree = owners.take(token);
        assert_eq!(
            owners
                .trees
                .borrow()
                .keys()
                .count(),
            0
        );
        assert_eq!(Rc::strong_count(&share), 2);
        drop(tree);
        assert_eq!(Rc::strong_count(&share), 1);
        let replacement = owners.insert(super::super::test_support::tree());
        let replacement_id = owners
            .trees
            .borrow()
            .keys()
            .next()
            .unwrap();
        assert_ne!(replacement_id, old_id);
        assert!(
            owners
                .trees
                .borrow()
                .get(old_id)
                .is_none()
        );
        drop(owners.take(replacement));
    }
}

use bstr::BStr;
use soma_command::command_borrow::CommandBorrow;
use soma_ui::mode::list::mode_tree::ModeTree;
use soma_ui::mode::list::nodes::TreeNodeId;
use soma_ui::mode::list::tree_model::{TreeSearch, TreeSearchResult};
use soma_ui::prompt::prompt::{PromptKeyResult, PromptResult};

/// Drives matching callbacks between individual UI traversal steps without borrowing the live tree across them.
pub(crate) struct TreeSearchController;

impl TreeSearchController {
    /// Matches a snapshotted row payload, falling back to the name sampled before its callback.
    fn matches(
        command: CommandBorrow<'_>,
        tree: &ModeTree,
        id: TreeNodeId,
        search: &TreeSearch,
        pattern: &BStr,
    ) -> bool {
        let (item, name) = {
            let state = tree
                .model()
                .borrow();
            let item = state.item(id);
            (
                item.itemdata()
                    .clone(),
                item.name()
                    .clone(),
            )
        };
        if let Some(found) = tree
            .with_mode(command.ui(), |context, callbacks| {
                (callbacks.search)(context, tree, item, pattern, search.ignore_case())
            })
            .flatten()
        {
            return found != 0;
        }
        search.matches_name(&name, pattern)
    }

    /// Walks the original preorder while observing each later row only after preceding callbacks have returned.
    pub(super) fn find(command: CommandBorrow<'_>, tree: &ModeTree, search: &TreeSearch) -> Option<TreeNodeId> {
        let pattern = search.pattern()?;
        let mut walk = search.walk(
            &tree
                .model()
                .borrow(),
        );
        while let Some(item) = walk.next_candidate() {
            let result = if Self::matches(command, tree, item, search, pattern) {
                TreeSearchResult::Match
            } else {
                TreeSearchResult::NoMatch
            };
            walk.record_result(item, result);
        }
        walk.found()
    }

    /// Expands ancestors and rebuilds before selecting and drawing a found row; no match leaves selection intact.
    pub(super) fn set_result(command: CommandBorrow<'_>, tree: &ModeTree) {
        let search = tree
            .model()
            .borrow()
            .search()
            .clone();
        let Some(item) = Self::find(command, tree, &search) else {
            return;
        };
        let tag = tree
            .model()
            .reveal_search_result(item);
        tree.rebuild(command.ui());
        tree.set_current(tag);
        tree.draw(command.ui());
        tree.mark_redraw(command.ui());
    }

    /// Replaces literal search and smart case; only handled incremental edits retain the prompt.
    pub(crate) fn search_callback(
        command: CommandBorrow<'_>,
        tree: &ModeTree,
        input: Option<&[u8]>,
        key: PromptKeyResult,
    ) -> PromptResult {
        tree.model()
            .borrow_mut()
            .search_mut()
            .set_pattern(input);
        if input.is_some_and(|input| !input.is_empty()) {
            Self::set_result(command, tree);
        }
        if key == PromptKeyResult::PROMPT_KEY_HANDLED {
            PromptResult::PROMPT_CONTINUE
        } else {
            PromptResult::PROMPT_CLOSE
        }
    }

    /// Replaces the format filter and redraws even for cancellation or empty input.
    pub(crate) fn filter_callback(
        command: CommandBorrow<'_>,
        tree: &ModeTree,
        input: Option<&[u8]>,
        key: PromptKeyResult,
    ) -> PromptResult {
        tree.model()
            .borrow_mut()
            .search_mut()
            .set_filter(input);
        Self::refresh_filter(command, tree);
        if key == PromptKeyResult::PROMPT_KEY_HANDLED {
            PromptResult::PROMPT_CONTINUE
        } else {
            PromptResult::PROMPT_CLOSE
        }
    }

    /// Clears filtering before the shared rebuild, draw and redraw sequence.
    pub(super) fn clear_filter(command: CommandBorrow<'_>, tree: &ModeTree) {
        tree.model()
            .borrow_mut()
            .search_mut()
            .set_filter(None);
        Self::refresh_filter(command, tree);
    }

    /// Applies a filter change after the state borrow ends, retaining the original publication order.
    fn refresh_filter(command: CommandBorrow<'_>, tree: &ModeTree) {
        tree.rebuild(command.ui());
        tree.draw(command.ui());
        tree.mark_redraw(command.ui());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_callbacks_observe_later_rows_without_reborrowing_live_state() {
        use soma_kernel::sort::SortCriteria;
        use soma_language::arg_value::ArgValue;
        use soma_language::args::Args;
        use soma_ui::mode::buffer::buffer_mode_state::BufferModeState;
        use soma_ui::mode::list::nodes::ObjectTag;
        use soma_ui::mode::list::tree_item::TreeItem;
        use soma_ui::mode::list::tree_mode::TreeMode;
        use soma_ui::mode::mode_ctx::ModeCtx;

        use crate::mode::list::input::tests::buffer_tree;
        use crate::test_fixtures;

        struct ReentrantSearch;
        impl TreeMode for ReentrantSearch {
            fn build(
                context: &mut ModeCtx<'_>,
                tree: &ModeTree,
                sort: &mut SortCriteria,
                tag: &mut ObjectTag,
                filter: Option<&BStr>,
            ) {
                BufferModeState::build(context, tree, sort, tag, filter);
            }
            fn search(
                context: &mut ModeCtx<'_>,
                tree: &ModeTree,
                item: TreeItem,
                pattern: &BStr,
                ignore_case: i32,
            ) -> Option<i32> {
                assert_eq!(pattern, b"needle".as_slice());
                let found = BufferModeState::search(context, tree, item, pattern, ignore_case);
                let first = tree
                    .model()
                    .borrow()
                    .view_name()
                    .is_none();
                if first {
                    tree.model()
                        .borrow_mut()
                        .search_mut()
                        .set_pattern(Some(b"replacement"));
                    tree.set_view_name(b"visited");
                    let ui = context.ui();
                    let buffers = ui
                        .formats()
                        .buffers();
                    // Replace the existing buffers' contents in place, keeping their identities.
                    for name in [b"first".as_slice(), b"second"] {
                        let order = buffers
                            .get(name)
                            .unwrap()
                            .order();
                        buffers
                            .commit(buffers.prepare_replace(name, order, b"needle".to_vec()))
                            .unwrap();
                    }
                }
                found
            }
        }
        let core = test_fixtures::test_core();
        let original = buffer_tree(&core, &[b"current", b"first", b"second"]);
        let mut args = Args::default();
        args.set(b'O', Some(ArgValue::from("name")), false);
        let tree = original
            .with_mode(core.ui_borrow(), |context, _| {
                ModeTree::for_mode::<ReentrantSearch>(context, Some(&args), &[])
            })
            .unwrap();
        tree.rebuild(core.ui_borrow());
        let second = tree
            .model()
            .borrow()
            .line(2)
            .item;
        let mut search = tree
            .model()
            .borrow()
            .search()
            .clone();
        search.set_pattern(Some(b"needle"));
        assert_eq!(
            TreeSearchController::find(core.command_borrow(), &tree, &search),
            Some(second),
            "current row uses pre-callback content, later rows use live content"
        );
        assert_eq!(
            tree.model()
                .borrow()
                .search()
                .pattern(),
            Some(
                b"replacement"
                    .as_slice()
                    .into()
            )
        );
    }

    #[test]
    fn search_and_filter_continue_only_for_handled_edits() {
        use crate::mode::list::input::tests::buffer_tree;
        use crate::test_fixtures as command_test_support;
        let core = command_test_support::test_core();
        let tree = buffer_tree(&core, &[]);
        for key in [
            PromptKeyResult::PROMPT_KEY_NOT_HANDLED,
            PromptKeyResult::PROMPT_KEY_HANDLED,
            PromptKeyResult::PROMPT_KEY_CLOSE,
            PromptKeyResult::PROMPT_KEY_MOVE,
        ] {
            for input in [None, Some(b"".as_slice())] {
                let expected = if key == PromptKeyResult::PROMPT_KEY_HANDLED {
                    PromptResult::PROMPT_CONTINUE
                } else {
                    PromptResult::PROMPT_CLOSE
                };
                tree.with_mode(core.ui_borrow(), |_, _| {
                    assert!(
                        TreeSearchController::search_callback(core.command_borrow(), &tree, input, key)
                            == expected
                    );
                    assert!(
                        TreeSearchController::filter_callback(core.command_borrow(), &tree, input, key)
                            == expected
                    );
                })
                .expect("live test mode");
            }
        }
    }
}

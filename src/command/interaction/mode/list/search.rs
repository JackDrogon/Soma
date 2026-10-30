use crate::command::CommandBorrow;
use crate::ui::mode::list::tree_model::{TreeSearch, TreeSearchResult};
use crate::ui::mode::list::{ModeTree, TreeNodeId};
use crate::ui::prompt::{PromptKeyResult, PromptResult};
use bstr::BStr;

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
    use crate::emulator::screen::Screen;
    use crate::ui::mode::Modes;
    use crate::ui::mode::list::{ObjectTag, TreeItem, test_support};
    use crate::ui::test_support as U;

    #[test]
    fn search_callbacks_observe_later_rows_without_reborrowing_live_state() {
        let fixture = crate::command::test_support::root::PaneFixture::new(0);
        let core = fixture.core();
        let mode = crate::ui::mode::test_support::install_mode_screen(
            core.ui_borrow(),
            fixture.pane(),
            Screen::default(),
        );
        let mut tree = test_support::tree();
        let current =
            U::mode_tree::add(&tree, None, TreeItem::None, ObjectTag::Value(0), b"current", None, false);
        let first = U::mode_tree::add(&tree, None, TreeItem::None, ObjectTag::Value(1), b"first", None, false);
        let second = U::mode_tree::add(&tree, None, TreeItem::None, ObjectTag::Value(2), b"second", None, false);
        U::mode_tree::build_lines(&tree, core.ui_borrow(), &[current, first, second], 0);
        test_support::lifetime(&tree).set(Some(mode));
        tree.callbacks_mut()
            .search = |_, tree, _, pattern, _| {
            assert_eq!(pattern, b"needle".as_slice());
            let mut state = tree
                .model()
                .borrow_mut();
            if state
                .view_name()
                .is_none()
            {
                let nodes = U::tree_model::snapshot_nodes(state.items());
                U::tree_model::item_mut(&mut state, nodes[1]).set_name(b"needle".into());
                U::tree_model::item_mut(&mut state, nodes[2]).set_name(b"needle".into());
                state
                    .search_mut()
                    .set_pattern(Some(b"replacement"));
                drop(state);
                tree.set_view_name(b"visited");
            }
            None
        };
        let mut search = U::tree_model::new_search(None);
        search.set_pattern(Some(b"needle"));
        assert_eq!(
            TreeSearchController::find(core.command_borrow(), &tree, &search),
            Some(second),
            "current row uses its pre-callback name, later rows use live names"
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
        let core = crate::command::test_support::test_core();
        crate::command::test_support::initialize_options(core.mux_borrow());
        let pane = crate::command::test_support::root::pane(&core, crate::kernel::geometry::Size::default());
        let mode = crate::ui::mode::test_support::install_mode_screen(core.ui_borrow(), pane, Screen::default());
        let tree = test_support::tree();
        U::mode_tree::with_screen_mut(&tree, |screen| {
            screen.init(
                core.ui_borrow()
                    .screen_resources(),
                20,
                2,
                0,
            )
        });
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
                Modes::new(core.ui_borrow())
                    .with_mode(mode, |_| {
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

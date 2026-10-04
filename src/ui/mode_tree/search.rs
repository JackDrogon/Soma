use super::*;

/// Literal byte matching with the ASCII folding used by mode searches.
pub(crate) fn literal_matches(data: &[u8], pattern: &[u8], ignore_case: bool) -> bool {
    if pattern.is_empty() {
        return true;
    }
    data.windows(pattern.len())
        .any(|candidate| {
            if ignore_case {
                candidate.eq_ignore_ascii_case(pattern)
            } else {
                candidate == pattern
            }
        })
}

/// Search/filter bytes and the smart-case/direction choices that belong to them.
#[derive(Clone)]
pub(in crate::ui::mode_tree) struct TreeSearch {
    pattern: Option<BString>,
    filter: Option<BString>,
    direction: ModeTreeSearchDirection,
    ignore_case: i32,
    no_matches: bool,
}

// Smart case folds ASCII unless the pattern explicitly asks for an uppercase byte.
fn is_lowercase(value: &[u8]) -> bool {
    !value
        .iter()
        .any(u8::is_ascii_uppercase)
}

impl TreeSearch {
    pub(super) fn new(filter: Option<&BStr>) -> Self {
        Self {
            pattern: None,
            filter: filter.map(BString::from),
            direction: ModeTreeSearchDirection::Forward,
            ignore_case: 0,
            no_matches: false,
        }
    }

    pub(super) fn filter(&self) -> Option<&BStr> {
        self.filter
            .as_ref()
            .map(|filter| filter.as_bstr())
    }
    pub(super) fn no_matches(&self) -> bool {
        self.no_matches
    }
    pub(super) fn set_no_matches(&mut self, no_matches: bool) {
        self.no_matches = no_matches;
    }
    pub(super) fn set_direction(&mut self, direction: ModeTreeSearchDirection) {
        self.direction = direction;
    }

    fn matches(&self, core: &CoreState, tree: &ModeTree, id: TreeNodeId, search: &BStr) -> bool {
        let (item, name) = {
            let state = tree
                .0
                .borrow();
            let item = state.item(id);
            (
                item.itemdata
                    .clone(),
                item.name
                    .clone(),
            )
        };
        if let Some(found) = tree
            .with_mode(core, |context, callbacks| {
                (callbacks.search)(context, tree, item, search, self.ignore_case)
            })
            .flatten()
        {
            return found != 0;
        }
        literal_matches(c_string_bytes(&name), c_string_bytes(search), self.ignore_case != 0)
    }

    fn find(&self, core: &CoreState, tree: &ModeTree) -> Option<TreeNodeId> {
        let search = self
            .pattern
            .as_ref()?
            .as_bstr();
        let (items, current) = {
            let state = tree
                .0
                .borrow();
            (
                state
                    .items
                    .snapshot_nodes(),
                state
                    .line(
                        state
                            .cursor
                            .current(),
                    )
                    .item,
            )
        };
        let current_index = items
            .iter()
            .position(|item| *item == current)
            .expect("current mode tree line must belong to the item tree");
        for distance in 1..items.len() {
            let index = if self.direction == ModeTreeSearchDirection::Forward {
                (current_index + distance) % items.len()
            } else {
                (current_index + items.len() - distance) % items.len()
            };
            let item = items[index];
            if self.matches(core, tree, item, search) {
                return Some(item);
            }
        }
        None
    }

    pub(super) fn set_result(core: &CoreState, tree: &ModeTree) {
        // Search callbacks can re-enter; retain the pattern, not a state borrow.
        let search = tree
            .0
            .borrow()
            .search
            .clone();
        let Some(item) = search.find(core, tree) else {
            return;
        };
        let tag = {
            let mut state = tree
                .0
                .borrow_mut();
            let tag = state
                .item(item)
                .tag;
            let mut parent = state
                .item(item)
                .parent;
            while let Some(id) = parent {
                let node = state.item_mut(id);
                node.expanded = true;
                parent = node.parent;
            }
            tag
        };
        tree.rebuild(core);
        tree.set_current(tag);
        tree.draw(core);
        tree.mark_redraw(core);
    }

    pub(super) fn search_callback(
        context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        input: Option<&[u8]>,
        key: PromptKeyResult,
    ) -> PromptResult {
        {
            let mut state = tree
                .0
                .borrow_mut();
            if input.is_none_or(<[u8]>::is_empty) {
                state
                    .search
                    .pattern = None;
            } else {
                let pattern = input.expect("nonempty search input");
                state
                    .search
                    .pattern = Some(BString::from(pattern));
                state
                    .search
                    .ignore_case = i32::from(is_lowercase(pattern));
            }
        }
        if input.is_some_and(|input| !input.is_empty()) {
            Self::set_result(context.core(), tree);
        }
        if key == PromptKeyResult::PROMPT_KEY_HANDLED {
            PromptResult::PROMPT_CONTINUE
        } else {
            PromptResult::PROMPT_CLOSE
        }
    }

    pub(super) fn filter_callback(
        context: &mut ModeCtx<'_>,
        tree: &ModeTree,
        input: Option<&[u8]>,
        key: PromptKeyResult,
    ) -> PromptResult {
        tree.0
            .borrow_mut()
            .search
            .filter = if input.is_none_or(<[u8]>::is_empty) {
            None
        } else {
            input.map(BString::from)
        };
        Self::refresh_filter(context.core(), tree);
        if key == PromptKeyResult::PROMPT_KEY_HANDLED {
            PromptResult::PROMPT_CONTINUE
        } else {
            PromptResult::PROMPT_CLOSE
        }
    }

    pub(super) fn clear_filter(core: &CoreState, tree: &ModeTree) {
        tree.0
            .borrow_mut()
            .search
            .filter = None;
        Self::refresh_filter(core, tree);
    }

    fn refresh_filter(core: &CoreState, tree: &ModeTree) {
        tree.rebuild(core);
        tree.draw(core);
        tree.mark_redraw(core);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod callback_results {
        use super::*;

        /// Given empty search/filter input, when its key result changes, then only HANDLED keeps the prompt open.
        #[test]
        fn search_and_filter_continue_only_for_handled_edits() {
            // Given
            let core = crate::app::core::test_support::test_core();
            crate::command::test_support::initialize_options(&core);
            let pane = crate::mux::window::test_support::pane(&core, crate::geometry::Size::default());
            let mode = crate::mux::window::test_support::install_mode_screen(&core, pane, Screen::default());
            let tree = crate::ui::mode_tree::test_support::tree();
            tree.with_screen_mut(|screen| screen.init(&core, 20, 2, 0));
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
                    // When / Then
                    core.modes()
                        .with_mode(mode, |context| {
                            assert!(TreeSearch::search_callback(context, &tree, input, key) == expected);
                            assert!(TreeSearch::filter_callback(context, &tree, input, key) == expected);
                        })
                        .expect("live test mode");
                }
            }
        }
    }

    mod smart_case {
        use super::*;
        /// Given byte patterns, when smart case is chosen, then only ASCII uppercase disables folding.
        #[test]
        fn non_utf8_bytes_do_not_disable_ascii_case_folding() {
            // Given
            let cases: [(&[u8], bool); 4] = [(b"", true), (b"ab\xff", true), (b"aB\xff", false), (b"123", true)];
            for (pattern, expected) in cases {
                // When
                let actual = is_lowercase(pattern);
                // Then
                assert_eq!(actual, expected, "pattern {pattern:?}");
            }
        }
    }
}

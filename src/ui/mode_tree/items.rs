use super::*;
use crate::terminal::utf8::Utf8State;

/// Mode-tree tags preserve object address identity across row rebuilds, not registry key numbering.
pub(crate) fn object_tag<T>(object: &T) -> u64 {
    ptr::from_ref(object).expose_provenance() as u64
}

/// Node ownership, saved expansion/tag state, and the flattened visible rows.
#[derive(Default)]
pub(in crate::ui::mode_tree) struct TreeItems {
    roots: Vec<TreeNodeId>,
    nodes: BTreeMap<TreeNodeId, ModeTreeItem>,
    saved_roots: Vec<TreeNodeId>,
    saved_nodes: BTreeMap<TreeNodeId, ModeTreeItem>,
    next_node_id: u64,
    lines: Vec<ModeTreeLine>,
    depth: u32,
    max_depth: u32,
}

impl TreeItems {
    fn find_saved_item(&self, roots: &[TreeNodeId], tag: u64) -> Option<&ModeTreeItem> {
        for id in roots {
            let item = &self.saved_nodes[id];
            if item.tag == tag {
                return Some(item);
            }
            if let Some(found) = self.find_saved_item(&item.children, tag) {
                return Some(found);
            }
        }
        None
    }

    fn remove_subtree(&mut self, target: TreeNodeId) {
        let item = self
            .nodes
            .remove(&target)
            .expect("mode tree item must belong to the tree");
        for child in item.children {
            self.remove_subtree(child);
        }
    }

    fn collect_nodes(&self, roots: &[TreeNodeId], collected: &mut Vec<TreeNodeId>) {
        for id in roots {
            collected.push(*id);
            self.collect_nodes(
                &self
                    .item(*id)
                    .children,
                collected,
            );
        }
    }

    pub(in crate::ui::mode_tree) fn item(&self, id: TreeNodeId) -> &ModeTreeItem {
        self.nodes
            .get(&id)
            .expect("mode tree node is absent")
    }

    pub(in crate::ui::mode_tree) fn item_mut(&mut self, id: TreeNodeId) -> &mut ModeTreeItem {
        self.nodes
            .get_mut(&id)
            .expect("mode tree node is absent")
    }

    pub(super) fn roots(&self) -> &[TreeNodeId] {
        &self.roots
    }

    pub(in crate::ui::mode_tree) fn lines(&self) -> &[ModeTreeLine] {
        &self.lines
    }

    pub(super) fn max_depth(&self) -> u32 {
        self.max_depth
    }

    pub(super) fn snapshot_nodes(&self) -> Vec<TreeNodeId> {
        let mut nodes = Vec::with_capacity(
            self.nodes
                .len(),
        );
        self.collect_nodes(&self.roots, &mut nodes);
        nodes
    }

    pub(in crate::ui::mode_tree) fn clear_tagged(&mut self, items: &[TreeNodeId]) {
        for id in items {
            let children = self
                .item(*id)
                .children
                .clone();
            self.item_mut(*id)
                .tagged = false;
            self.clear_tagged(&children);
        }
    }

    pub(super) fn add(
        &mut self,
        parent: Option<TreeNodeId>,
        itemdata: TreeItem,
        tag: u64,
        name: &[u8],
        text: Option<&[u8]>,
        expanded: bool,
    ) -> TreeNodeId {
        let text_log = match text {
            Some(text) => c_string_bytes(text),
            None => b"",
        };
        crate::log_debug!("mode_tree_add: {tag}, {} {}", LogBytes(c_string_bytes(name)), LogBytes(text_log));
        let saved = self.find_saved_item(&self.saved_roots, tag);
        let preserve_tagged = parent.is_none_or(|parent| {
            self.item(parent)
                .expanded
        });
        let (item_expanded, item_tagged) = match saved {
            Some(saved) if preserve_tagged => (saved.expanded, saved.tagged),
            Some(saved) => (saved.expanded, false),
            None => (expanded, false),
        };
        let id = TreeNodeId(self.next_node_id);
        self.next_node_id += 1;
        let item = ModeTreeItem {
            parent,
            itemdata,
            line: 0,
            key: Key::default(),
            keystr: BString::default(),
            keylen: 0,
            tag,
            name: BString::from(name),
            text: text.map(BString::from),
            expanded: item_expanded,
            tagged: item_tagged,
            draw_as_parent: false,
            no_tag: false,
            align: Align::Default,
            children: Vec::new(),
        };
        self.nodes
            .insert(id, item);
        if let Some(parent) = parent {
            self.item_mut(parent)
                .children
                .push(id);
        } else {
            self.roots
                .push(id);
        }
        id
    }

    pub(super) fn remove(&mut self, item: TreeNodeId) {
        let parent = self
            .item(item)
            .parent;
        if let Some(parent) = parent {
            self.item_mut(parent)
                .children
                .retain(|id| *id != item);
        } else {
            self.roots
                .retain(|id| *id != item);
        }
        self.remove_subtree(item);
    }

    pub(super) fn clear_nodes(&mut self) {
        self.roots
            .clear();
        self.nodes
            .clear();
    }

    pub(super) fn begin_rebuild(&mut self) {
        self.saved_roots = mem::take(&mut self.roots);
        self.saved_nodes = mem::take(&mut self.nodes);
    }

    pub(super) fn finish_rebuild(&mut self) -> Vec<TreeNodeId> {
        self.saved_roots
            .clear();
        self.saved_nodes
            .clear();
        self.lines
            .clear();
        self.max_depth = 0;
        self.roots
            .clone()
    }

    pub(super) fn enter_depth(&mut self, roots: &[TreeNodeId], depth: u32) -> i32 {
        self.depth = depth;
        self.max_depth = self
            .max_depth
            .max(depth);
        roots
            .iter()
            .all(|id| {
                self.item(*id)
                    .children
                    .is_empty()
            }) as i32
    }

    pub(super) fn push_line(
        &mut self,
        id: TreeNodeId,
        depth: u32,
        last: bool,
        flat: i32,
    ) -> (u32, bool, Vec<TreeNodeId>, TreeItem) {
        let line = self
            .lines
            .len() as u32;
        self.lines
            .push(ModeTreeLine {
                item: id,
                depth,
                last: last as i32,
                flat,
            });
        let node = self.item_mut(id);
        node.line = line;
        (
            line,
            node.expanded,
            node.children
                .clone(),
            node.itemdata
                .clone(),
        )
    }

    pub(super) fn assign_key(&mut self, utf8: &Utf8State, id: TreeNodeId, line: u32, key: Option<Key>) {
        // The key callback may have removed the node.
        let Some(node) = self
            .nodes
            .get_mut(&id)
        else {
            return;
        };
        node.key = match key {
            Some(Key::UNKNOWN) => Key::NONE,
            Some(key) => key,
            None if line < 10 => Key::from((u32::from(b'0') + line) as u64),
            None if line < 36 => Key::from((u32::from(b'a') + line - 10) as u64) | KeyModifiers::META,
            None => Key::NONE,
        };
        if node.key == Key::NONE {
            node.keystr
                .clear();
            node.keylen = 0;
        } else {
            node.keystr = node
                .key
                .name(utf8, false);
            node.keylen = node
                .keystr
                .len();
        }
    }

    pub(super) fn line_for_tag(&self, tag: u64) -> Option<u32> {
        self.lines
            .iter()
            .position(|line| {
                self.item(line.item)
                    .tag
                    == tag
            })
            .map(|index| index as u32)
    }

    pub(super) fn tagged_count(&self) -> u32 {
        self.lines
            .iter()
            .filter(|line| {
                self.item(line.item)
                    .tagged
            })
            .count() as u32
    }

    pub(super) fn tagged_snapshot(&self) -> Vec<TreeItem> {
        self.lines
            .iter()
            .filter_map(|line| {
                let item = self.item(line.item);
                item.tagged
                    .then(|| {
                        item.itemdata
                            .clone()
                    })
            })
            .collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use bstr::BString;
    use std::collections::BTreeMap;

    mod rebuild_state {
        use super::*;

        /// Given an initial expansion request, when a row is rebuilt, then saved state overrides every request.
        #[test]
        fn saved_expansion_overrides_both_open_requests_and_closed_requests() {
            for requested in [true, false, true] {
                for saved in [None, Some(false), Some(true)] {
                    // Given
                    let mut items = TreeItems::default();
                    if let Some(expanded) = saved {
                        items.add(None, TreeItem::None, 7, b"row", None, expanded);
                        items.begin_rebuild();
                    }
                    // When
                    let row = items.add(None, TreeItem::None, 7, b"row", None, requested);
                    let (_, expanded, _, _) = items.push_line(row, 0, true, 1);
                    // Then
                    assert_eq!(expanded, saved.unwrap_or(requested), "saved={saved:?}, request={requested}");
                }
            }
        }

        /// Given a tagged child under an expanded parent, when rebuilt under a collapsed parent,
        /// then expansion survives, the hidden tag clears and removing the parent drops its subtree.
        #[test]
        fn rebuilding_restores_expansion_but_not_hidden_tags() {
            // Given
            let mut items = TreeItems::default();
            let parent = items.add(None, TreeItem::None, 1, b"parent", None, true);
            let child = items.add(Some(parent), TreeItem::None, 2, b"child", None, true);
            items
                .item_mut(child)
                .tagged = true;
            let sibling = items.add(None, TreeItem::None, 3, b"sibling", None, false);
            assert_eq!(items.snapshot_nodes(), [parent, child, sibling]);

            // When
            items.begin_rebuild();
            let parent = items.add(None, TreeItem::None, 1, b"parent", None, false);
            items
                .item_mut(parent)
                .expanded = false;
            let child = items.add(Some(parent), TreeItem::None, 2, b"child", None, false);
            let sibling = items.add(None, TreeItem::None, 3, b"sibling", None, true);
            items.finish_rebuild();

            // Then
            assert_eq!(
                (
                    items
                        .item(child)
                        .expanded,
                    items
                        .item(child)
                        .tagged
                ),
                (true, false)
            );
            assert!(
                !items
                    .item(sibling)
                    .expanded
            );
            assert_eq!(items.snapshot_nodes(), [parent, child, sibling]);
            items.remove(parent);
            assert_eq!(items.snapshot_nodes(), [sibling]);
        }
    }

    mod callbacks {
        use super::*;

        /// A standalone three-row tree with a two-row viewport and no live mode.
        fn tree() -> ModeTree {
            let tree = test_support::tree();
            for tag in 0..3 {
                let node = tree.add(None, TreeItem::None, tag, b"node", None, false);
                tree.0
                    .borrow_mut()
                    .items
                    .push_line(node, 0, false, 1);
            }
            tree
        }

        /// Given visible rows, when keys tag and clear them, then the current row and visible tags stay aligned.
        #[test]
        fn tag_keys_keep_the_selected_row_and_clear_all_tags() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let tree = tree();
            tree.set_current(1);
            let mut key = Key::from_char('t');
            // When
            tree.handle_key(&core, None, &mut key, None, None, None);
            // Then
            assert_eq!(tree.tagged_count(), 1, "one selected row must be tagged");
            assert_eq!(
                tree.0
                    .borrow()
                    .cursor
                    .current(),
                1,
                "keyboard tagging must not advance"
            );
            // When
            key = Key::from_char('T');
            tree.handle_key(&core, None, &mut key, None, None, None);
            // Then
            assert_eq!(tree.tagged_count(), 0, "clear-tags key must remove visible tags");
        }

        /// Given tagged rows, when a callback clears visible rows, then the snapshot is still fully visited.
        #[test]
        fn tagged_callbacks_can_mutate_the_tree_without_borrowing_the_iteration() {
            // Given
            let tree = tree();
            for node in tree
                .0
                .borrow_mut()
                .items
                .nodes
                .values_mut()
            {
                node.tagged = true;
            }
            let mut called = 0;
            // When
            tree.each_tagged(
                |_| {
                    called += 1;
                    tree.0
                        .borrow_mut()
                        .items
                        .lines
                        .clear();
                    tree.select_top();
                },
                false,
            );
            // Then
            assert_eq!(called, 3, "every tagged row was snapshotted");
        }

        /// Given no tags, when iteration includes the current row, then precisely one callback runs.
        #[test]
        fn untagged_iteration_only_includes_current_when_requested() {
            // Given
            let tree = tree();
            let mut called = 0;
            // When / Then
            tree.each_tagged(|_| called += 1, false);
            assert_eq!(called, 0);
            tree.each_tagged(|_| called += 1, true);
            assert_eq!(called, 1);
        }

        /// Given a selected last row, when that row disappears, then selection falls back to its predecessor.
        #[test]
        fn missing_tag_keeps_selection_within_the_remaining_rows() {
            // Given
            let tree = tree();
            assert!(tree.set_current(2));
            tree.0
                .borrow_mut()
                .items
                .lines
                .pop();
            // When
            let found = tree.set_current(2);
            // Then
            let state = tree
                .0
                .borrow();
            assert!(!found, "removed tag must not be found");
            assert_eq!(
                (
                    state
                        .cursor
                        .current(),
                    state
                        .cursor
                        .offset()
                ),
                (1, 0),
                "selection must remain visible"
            );
        }

        /// Given tagged rows, when a callback removes all nodes, then every snapshotted row is still visited.
        #[test]
        fn tagged_snapshot_survives_removal_during_callbacks() {
            // Given
            let tree = tree();
            for item in tree
                .0
                .borrow_mut()
                .items
                .nodes
                .values_mut()
            {
                item.tagged = true;
            }
            let mut visits = 0;
            // When
            tree.each_tagged(
                |_| {
                    visits += 1;
                    let mut state = tree
                        .0
                        .borrow_mut();
                    state
                        .items
                        .clear_nodes();
                    state
                        .items
                        .lines
                        .clear();
                },
                false,
            );
            // Then
            assert_eq!(visits, 3, "all rows were snapshotted before the first callback");
        }
    }

    fn item(tag: u64) -> ModeTreeItem {
        ModeTreeItem {
            parent: None,
            itemdata: TreeItem::None,
            line: 0,
            key: Key::NONE,
            keystr: BString::default(),
            keylen: 0,
            tag,
            name: BString::default(),
            text: None,
            expanded: false,
            tagged: false,
            draw_as_parent: false,
            no_tag: false,
            align: Align::Default,
            children: Vec::new(),
        }
    }

    fn add_child(
        items: &mut BTreeMap<TreeNodeId, ModeTreeItem>,
        parent: TreeNodeId,
        child: TreeNodeId,
        tag: u64,
    ) {
        let mut child_item = item(tag);
        child_item.parent = Some(parent);
        items.insert(child, child_item);
        items
            .get_mut(&parent)
            .unwrap()
            .children
            .push(child);
    }

    #[test]
    fn item_lookup_uses_preorder_first_match() {
        let root = TreeNodeId(1);
        let child = TreeNodeId(2);
        let sibling = TreeNodeId(3);
        let mut items = BTreeMap::from([(root, item(1)), (sibling, item(9))]);
        add_child(&mut items, root, child, 9);
        items
            .get_mut(&child)
            .unwrap()
            .expanded = true;
        items
            .get_mut(&child)
            .unwrap()
            .tagged = true;
        let roots = [root, sibling];

        let items = TreeItems {
            saved_nodes: items,
            saved_roots: roots.to_vec(),
            ..TreeItems::default()
        };
        let found = items
            .find_saved_item(&items.saved_roots, 9)
            .unwrap();
        assert!(std::ptr::eq(found, &items.saved_nodes[&child]));
        assert_eq!((found.expanded, found.tagged), (true, true));
        assert!(
            items
                .find_saved_item(&items.saved_roots, 99)
                .is_none()
        );
        assert!(
            items
                .find_saved_item(&[], 9)
                .is_none()
        );
    }

    #[test]
    fn saved_state_preserves_expansion_and_visible_tags() {
        for (has_saved, preserve_tagged, expanded, expected) in [
            (true, true, false, (true, true)),
            (true, false, false, (true, false)),
            (false, true, true, (true, false)),
            (false, true, false, (false, false)),
        ] {
            let mut items = TreeItems::default();
            if has_saved {
                let saved = items.add(None, TreeItem::None, 9, b"saved", None, true);
                items
                    .item_mut(saved)
                    .tagged = true;
                items.begin_rebuild();
            }
            let parent = (!preserve_tagged).then(|| items.add(None, TreeItem::None, 1, b"parent", None, false));
            let restored = items.add(parent, TreeItem::None, 9, b"saved", None, expanded);
            let restored = items.item(restored);
            assert_eq!((restored.expanded, restored.tagged), expected);
        }
    }

    #[test]
    fn item_collection_uses_tree_preorder() {
        let root = TreeNodeId(1);
        let child = TreeNodeId(2);
        let grandchild = TreeNodeId(3);
        let sibling = TreeNodeId(4);
        let mut items = BTreeMap::from([(root, item(1)), (sibling, item(4))]);
        add_child(&mut items, root, child, 2);
        add_child(&mut items, child, grandchild, 3);
        let roots = [root, sibling];
        let expected = vec![root, child, grandchild, sibling];
        let mut collected = Vec::new();
        let items = TreeItems {
            nodes: items,
            roots: roots.to_vec(),
            ..TreeItems::default()
        };

        items.collect_nodes(&items.roots, &mut collected);
        assert_eq!(collected, expected);
        collected.clear();
        items.collect_nodes(&[], &mut collected);
        assert!(collected.is_empty());
    }

    #[test]
    fn node_ids_survive_sibling_growth() {
        let first = TreeNodeId(1);
        let mut items = BTreeMap::from([(first, item(1))]);
        for tag in 2..100_u64 {
            items.insert(TreeNodeId(tag), item(tag));
        }
        assert_eq!(items[&first].tag, 1);
    }

    #[test]
    fn item_removal_drops_the_subtree_only() {
        let first = TreeNodeId(1);
        let target = TreeNodeId(2);
        let last = TreeNodeId(3);
        let child = TreeNodeId(20);
        let mut items = BTreeMap::from([(first, item(1)), (target, item(2)), (last, item(3))]);
        add_child(&mut items, target, child, 20);
        let mut items = TreeItems {
            nodes: items,
            ..TreeItems::default()
        };

        items.remove_subtree(target);

        assert_eq!(
            items
                .nodes
                .len(),
            2
        );
        assert_eq!(
            items
                .item(first)
                .tag,
            1
        );
        assert_eq!(
            items
                .item(last)
                .tag,
            3
        );
        assert!(
            !items
                .nodes
                .contains_key(&child)
        );
    }
}

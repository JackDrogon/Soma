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

pub(super) fn mode_tree_find_item<'a>(
    items: &'a BTreeMap<TreeNodeId, ModeTreeItem>,
    roots: &[TreeNodeId],
    tag: u64,
) -> Option<&'a ModeTreeItem> {
    for id in roots {
        let item = &items[id];
        if item.tag == tag {
            return Some(item);
        }
        if let Some(found) = mode_tree_find_item(items, &item.children, tag) {
            return Some(found);
        }
    }
    None
}

pub(super) fn mode_tree_restore_state(
    saved: Option<&ModeTreeItem>,
    preserve_tagged: bool,
    initial_expanded: i32,
) -> (i32, i32) {
    match saved {
        Some(saved) if preserve_tagged => (saved.expanded, saved.tagged),
        Some(saved) => (saved.expanded, 0),
        None if initial_expanded == -1 => (1, 0),
        None => (initial_expanded, 0),
    }
}

pub(super) fn mode_tree_remove_item(items: &mut BTreeMap<TreeNodeId, ModeTreeItem>, target: TreeNodeId) {
    let item = items
        .remove(&target)
        .expect("mode tree item must belong to the tree");
    for child in item.children {
        mode_tree_remove_item(items, child);
    }
}

pub(super) fn mode_tree_collect_items(
    items: &BTreeMap<TreeNodeId, ModeTreeItem>,
    roots: &[TreeNodeId],
    collected: &mut Vec<TreeNodeId>,
) {
    for id in roots {
        collected.push(*id);
        mode_tree_collect_items(items, &items[id].children, collected);
    }
}
impl TreeItems {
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
        mode_tree_collect_items(&self.nodes, &self.roots, &mut nodes);
        nodes
    }

    pub(in crate::ui::mode_tree) fn clear_tagged(&mut self, items: &[TreeNodeId]) {
        for id in items {
            let children = self
                .item(*id)
                .children
                .clone();
            self.item_mut(*id)
                .tagged = 0;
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
        expanded: i32,
    ) -> TreeNodeId {
        let text_log = match text {
            Some(text) => c_string_bytes(text),
            None => b"",
        };
        crate::log_debug!("mode_tree_add: {tag}, {} {}", LogBytes(c_string_bytes(name)), LogBytes(text_log));
        let saved = mode_tree_find_item(&self.saved_nodes, &self.saved_roots, tag);
        let preserve_tagged = parent.is_none_or(|parent| {
            self.item(parent)
                .expanded
                != 0
        });
        let (item_expanded, item_tagged) = mode_tree_restore_state(saved, preserve_tagged, expanded);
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
            draw_as_parent: 0,
            no_tag: 0,
            align: 0,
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
        mode_tree_remove_item(&mut self.nodes, item);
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
            node.expanded != 0,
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
                    != 0
            })
            .count() as u32
    }

    pub(super) fn tagged_snapshot(&self) -> Vec<TreeItem> {
        self.lines
            .iter()
            .filter_map(|line| {
                let item = self.item(line.item);
                (item.tagged != 0).then(|| {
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

    mod callbacks {
        use super::*;

        /// A standalone three-row tree with a two-row viewport and no live mode.
        fn tree() -> ModeTree {
            let tree = test_support::tree();
            for tag in 0..3 {
                let node = tree.add(None, TreeItem::None, tag, b"node", None, 0);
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
            let core = crate::app::core::test_core();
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
                node.tagged = 1;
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
                item.tagged = 1;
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
            expanded: 0,
            tagged: 0,
            draw_as_parent: 0,
            no_tag: 0,
            align: 0,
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
            .expanded = 1;
        items
            .get_mut(&child)
            .unwrap()
            .tagged = 1;
        let roots = [root, sibling];

        let found = mode_tree_find_item(&items, &roots, 9).unwrap();
        assert!(std::ptr::eq(found, &items[&child]));
        assert_eq!((found.expanded, found.tagged), (1, 1));
        assert!(mode_tree_find_item(&items, &roots, 99).is_none());
        assert!(mode_tree_find_item(&items, &[], 9).is_none());
    }

    #[test]
    fn saved_state_preserves_expansion_and_visible_tags() {
        let mut saved = item(9);
        saved.expanded = 1;
        saved.tagged = 1;

        assert_eq!(mode_tree_restore_state(Some(&saved), true, 0), (1, 1));
        assert_eq!(mode_tree_restore_state(Some(&saved), false, 0), (1, 0));
        assert_eq!(mode_tree_restore_state(None, true, -1), (1, 0));
        assert_eq!(mode_tree_restore_state(None, true, 0), (0, 0));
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

        mode_tree_collect_items(&items, &roots, &mut collected);
        assert_eq!(collected, expected);
        collected.clear();
        mode_tree_collect_items(&items, &[], &mut collected);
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

        mode_tree_remove_item(&mut items, target);

        assert_eq!(items.len(), 2);
        assert_eq!(items[&first].tag, 1);
        assert_eq!(items[&last].tag, 3);
        assert!(!items.contains_key(&child));
    }
}

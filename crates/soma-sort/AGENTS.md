# soma-sort

对象列表与选择模式共用的排序选择器、比较值、排序循环，以及与 glibc `qsort` 结果一致的稳定排序（上游 `sort.c`）。
各上下文自己的排序键（session、pane、client、buffer、按键）在各自 crate 里，只把比较值交给这里。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `sort.rs` | `SortOrder`、`SortCriteria`、`Primary`/`Rank`、`keys_from_ranks` 与 `sort_qsort` |

## 设计约束

- `SortOrder` 的拼写与循环顺序用户可见（`-O` 参数、choose 模式的 `O` 键）；改动对照上游 `sort.c`。
- 比较相等时的次序要与 glibc 的归并排序一致，不换成 `sort_unstable`。

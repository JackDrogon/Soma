# soma-buffer

paste buffer 的存储、命名与顺序（上游 `paste.c`）。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `paste_store.rs` | `PasteStore`：命名与自动命名、顺序、数量上限与增删改查 |
| `paste_buffer.rs` | 拥有型 `PasteBuffer` 与它的排序比较器 |

## 设计约束

- 保留原始数据字节与名字清理语义；删除、替换与通知的时机跟随上游。
- buffer 不依赖 events：增删的通知由调用方在原点派发。

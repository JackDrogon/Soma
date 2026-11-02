# soma-environ

server、session、client 与子进程的环境变量集合（上游 `environ.c`）。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `environment.rs` | 有序的原始字节环境，含隐藏与显式清除的条目 |
| `environment_entry_view.rs` | 名字、值与导出可见性的借用视图 |

## 设计约束

- 名字与值是不含 NUL 的原始字节（POSIX 环境契约），不做 UTF-8 往返。
- 清除的条目保留在集合里，叠加时才能区分“删除”与“继承”。

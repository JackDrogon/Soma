# soma-slots

代际 slot 存储；使用入口见 [README](README.md)。本文件只讲内部布局与局部约束。

## 文件布局

| 位置 | 内容 |
| ---- | ---- |
| `src/key.rs` | `Key`、`KeyData` 与 `key_type!` |
| `src/slot_map.rs` | 代际 slot 表与最小堆空闲表 |
| `src/companion_slots.rs` | 伴随值存储与注册冲突 |

## 测试约束

- `KeyData::from_parts` 只供本 crate 自己的测试使用，`key_type!` 不生成数字构造器。
- 其他 crate 的测试从真实表 `insert` 取 key；过期 key 先插入再删除，“不在这张表里”的 key 由同类型的另一张表签发。
- 单元测试与实现同文件；公开 API 的契约和可运行示例放在对应项的 rustdoc，端到端 doctest 放在 `src/lib.rs`。

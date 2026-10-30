# soma-slots

不透明的 typed key、代际 slot 表及伴随存储。只用 `std`，没有任何依赖。

## 它解决什么问题

Soma 的 session、window、pane、client 等模型对象和 runtime 的 I/O 资源都按“slot 编号 + 代数”寻址：
值删除后 slot 可以复用，但复用时代数加一，旧 key 从此查不到新值，而不是悄悄指向别的对象。
这一套存储逻辑 kernel 的模型 registry 和 runtime 的资源表都要用；runtime 不能依赖 kernel（kernel 装的是领域值），
复制一份又会形成两份实现，所以下沉成这个 crate（[重做设计](../../docs/slots-design.md)）。

## 公开接口

| 项 | 作用 |
|---|---|
| `key_type!` | 声明私有字段的 typed key，统一派生比较、排序、哈希与调试能力 |
| `Key` / `KeyData` | `key.data()` 只读访问不透明身份；`slot()` 从 1 开始，`generation()` 非零；排序先比较代数，再比较 slot；`{:#x}` 打印打包值（日志里代替 C 的 `%p` 给对象起名） |
| `SlotMap<K, V>` | `insert` 签发新 key，`get`/`get_mut`/`remove` 只认匹配代数；`contains_key` 判断存活，`is_removed` 判断已删除；`len`/`is_empty` 为常数时间；`iter`/`iter_mut`、`keys`、`values`/`values_mut` 按 slot 顺序遍历 |
| `CompanionSlots<K, T>` | 挂在另一张表签发的 key 上，不签发 key、不保活签发方；提供 `register`、`get`/`get_mut`、`take` 与 `iter_mut` |
| `CompanionError` | 注册冲突：同代数为 `AlreadyRegistered`，其他代数占用为 `StaleOccupant`；均不替换旧值 |

规则：

- 删除只清值，保留代数；复用编号最小的空 slot 时代数前进，旧 key 一律失效。空闲 slot 用最小堆维护。
- 代数已无法前进的空 slot 永久退休，不再复用。
- slot 编号是 `u32`：需要追加新 slot 而编号空间耗尽时，`insert` 会 panic。
- key 不保活值，也不含表身份；只能交给签发它的表解释。同一种 key 类型的不同表可能签发相等的 key。
- 生产构建没有从数字构造 key 的入口。`test-support` 仅供测试夹具开启 `KeyData::from_parts`；宏生成的
  `KeyType::from_parts` 只在声明方的 `cfg(test)` 或声明方自己的 `test-support` feature 下存在（别的 crate 的测试夹具
  经后者构造它的 key），所以声明方须声明 `test-support` feature（或经 check-cfg 声明该值），并让它与测试构建打开
  `soma-slots/test-support`。
- 伴随值生命周期独立；签发方删除值不会删除伴随值，复用 slot 前须显式 `take` 旧代数的伴随值。

```rust
use soma_slots::{key_type, CompanionSlots, SlotMap};

key_type! { struct ItemKey; }

let mut items = SlotMap::<ItemKey, _>::new();
let mut labels = CompanionSlots::default();
let old = items.insert("first");
labels.register(old, "label").unwrap();
assert_eq!(items.remove(old), Some("first"));
let new = items.insert("second");
assert_eq!(items.get(old), None);
assert_eq!(items.get(new), Some(&"second"));
assert_eq!(labels.take(old), Some("label"));
labels.register(new, "new label").unwrap();
```

每个公开项的契约和可运行示例见 crate 文档；`src/lib.rs` 提供端到端 doctest。

## 谁依赖它

只允许 `soma-kernel`（经 `kernel::slots` 重导出给其他上下文）和 `soma-runtime`（资源表 `IoResources` 的 `SlotMap<ResourceId, _>`）直接依赖，
由 `tests/source/check.py` 的 `STANDALONE_PACKAGES` 检查。

## 测试

```sh
just test-lib          # 含 -p soma-slots
```

单元测试分别在 `src/key.rs`、`src/slot_map.rs` 和 `src/companion_slots.rs`：零值拒绝、身份排序、最小空闲
slot 复用、过期 key 拒绝、耗尽代数退休、删除状态、长度与迭代顺序，以及伴随值的冲突、迁移和独立生命周期。
公开 API 的示例作为 doctest 运行。

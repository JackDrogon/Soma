# soma-slots

不透明的 typed key、代际 slot 表及伴随存储。

## 公开接口

| 项 | 作用 |
|---|---|
| `key_type!` | 声明 typed key |
| `Key` / `KeyData` | 不透明身份与只读诊断数据 |
| `SlotMap<K, V>` | 签发 key、存取与遍历值 |
| `CompanionSlots<K, T>` | 按签发方的 key 存取伴随值 |
| `CompanionError` | 伴随值注册冲突 |

```rust
use soma_slots::companion_slots::CompanionSlots;
use soma_slots::key_type;
use soma_slots::slot_map::SlotMap;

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

## 测试

```sh
just test-lib          # 含 -p soma-slots
```

接口契约与端到端 doctest 见 [rustdoc](src/lib.rs)；拆分理由见[设计](../../docs/slots-design.md)，维护约束见 [AGENTS.md](AGENTS.md)。

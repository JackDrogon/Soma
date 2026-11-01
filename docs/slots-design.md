# `soma-slots` 重做：不可伪造的 key 与完整的 slot 表

2026-10-22，lead 设计。用户原话：“这里的soma-slot我感觉实现api和代码写的不行啊”“不够rust best prattice”。
进度与证据：[`_ref/progress/slots-redesign/`](../_ref/progress/slots-redesign/README.md)。

## 1. 现状的问题（2026-10-22 取证）

| # | 问题 | 证据 |
|---|---|---|
| 1 | key 可被任意伪造：`GenerationalKey::from_parts` 是每个 key 类型上的公开 trait 方法 | 生产代码 0 处需要；测试 103 处伪造 key，56 处只为此导入 trait |
| 2 | trait 暴露表示，编码各写一份：`model_key!` 打包成 `NonZeroU64`，`ResourceId` 存两个 `NonZeroU32`；`from_parts` 返回 `Option`，`insert` 里因此有三处 `.expect` | `crates/soma-kernel/src/model_key.rs`、`crates/soma-runtime/src/identity.rs` |
| 3 | 第二事实源：`kernel::CompanionSlots` 自己再写一遍 `slot_index`，并 `(index + 1) as u32` | `crates/soma-kernel/src/companion_slots.rs:95,117` |
| 4 | `insert` 每次线性扫描找可复用 slot，O(n) | `reusable_slot_index` |
| 5 | 缺基本 API：没有 `len`、`is_empty`、`contains_key`、按 `(K, &V)` 遍历 | owner 用 `keys().count()`、先取 key 再 `get` |
| 6 | 组合子链（`then_some(..).flatten()`、`and_then(..).is_some_and(..)`）违反仓库写法约定；测试只有 2 个 | `generational_slots.rs` |

生产代码读 key 内部只有诊断：USDT probe 参数（`trace.rs`、`server/pane_endpoint.rs`）与布局调试日志（`layout_tree.rs`）。

## 2. 决定

### 2.1 key：不透明的 `KeyData` 与 `key_type!`

- `soma_slots::KeyData`：`#[repr(transparent)] struct KeyData(NonZeroU64)`，打包 `(generation << 32) | slot`——**与今天 model key
  的表示与 `Ord` 完全相同**，`BTreeMap<PaneKey, _>`、`BTreeMap<WindowKey, _>` 的遍历顺序不变。派生 `Clone, Copy, PartialEq, Eq,
  PartialOrd, Ord, Hash`；`Debug` 写成 `{slot}v{generation}`。
  - `pub const fn slot(self) -> u32`、`pub const fn generation(self) -> u32`：只读，供诊断（日志、USDT 参数）。
  - 构造只有两处：`SlotMap` 内部（crate 私有）；`#[cfg(any(test, feature = "test-support"))] pub const fn from_parts(slot, generation)
    -> Option<Self>`（测试夹具，零值返回 `None`）。生产构建里没有任何办法伪造 key。
- `pub trait Key: Copy + Eq + Ord + Hash + Debug + From<KeyData>`，唯一方法 `fn data(self) -> KeyData`。
- `#[macro_export] macro_rules! key_type`：`$(#[$meta])* $vis struct $Name;`（可多个）生成 `#[repr(transparent)] $vis struct $Name(KeyData)`，
  派生同上，`impl From<KeyData>`、`impl Key`，以及 `#[cfg(test)] pub fn from_parts(slot: u32, generation: u32) -> Option<Self>`
  （在展开它的 crate 的测试里可用；调用 `KeyData::from_parts`，所以测试构建要打开 `soma-slots/test-support`）。
- kernel 的 `model_key!` 改为在 `key_type!` 外加共享文档；`ResourceId` 改用 `key_type!`（得到 `Ord`，构造只剩表内与测试夹具）。
- 读内部一律写 `key.data().slot()` / `key.data().generation()`。

### 2.2 `SlotMap<K: Key, V>`（替代 `GenerationalSlots`）

- 语义不变：删除只清值、保留代数；复用 slot 时代数加一；代数已到 `u32::MAX` 的空 slot 永久退休；**复用最小编号的空 slot**（与今天相同，
  `keys`/`values`/`iter` 的顺序因此不变）；遍历按 slot 顺序。
- 实现：`slots: Vec<Slot<V>>`（`Slot { generation: NonZeroU32, value: Option<V> }`），`free: BinaryHeap<Reverse<u32>>` 存可复用的空 slot 下标，
  `len: usize`。`insert` O(log n)，其余 O(1)。
- API：`new`、`Default`、`insert(V) -> K`、`get`、`get_mut`、`remove`、`contains_key`、`is_removed`（本表发出过且已删除，包括 slot 已被复用；
  key 不可伪造后这条判断才可靠）、`len`、`is_empty`、`iter() -> (K, &V)`、`iter_mut() -> (K, &mut V)`、`keys`、`values`、`values_mut`。
- 内部只有一处不变量断言：slot 编号用尽（`u32` 不够表示新下标）时 `insert` panic，带说明。

### 2.3 `CompanionSlots` 搬进 `soma-slots`

它是“挂在别的表发出的 key 上的值”，要读 key 的 slot 下标；放在 key 表示所在的 crate，才能删掉重复的 `slot_index` 与 `as u32`。API 与语义不变
（`register`、`get`、`get_mut`、`take`、`iter_mut`，`CompanionError::{AlreadyRegistered, StaleOccupant}`），kernel 根照旧重导出
`CompanionSlots`、`CompanionError`，使用方路径不变。

### 2.4 依赖与 feature

- `soma-slots` 新增 feature `test-support`（只打开 `KeyData::from_parts`）。打开它的只有 dev-dependencies：`soma-unit`、根 package（parser bench）、
  `soma-runtime` 自己的测试；`soma-runtime` 的 `test-support` feature 连带打开它。普通构建不含。
- 仍只用 std；`STANDALONE_PACKAGES` 不变（只有 kernel 与 runtime 依赖）。

### 2.5 rustdoc 与 doctest

用户补充（2026-10-22）：“也缺少doctest和足够的rust doc支持啊”。

- `soma-slots`：每个公开项（`KeyData` 及其方法、`Key`、`key_type!`、`SlotMap` 及每个方法、`CompanionSlots` 及每个方法、
  `CompanionError`）都有说明契约的文档和**可运行的 `# Examples`**；会 panic 的写 `# Panics`。crate 文档给一段完整用法。
  `#![deny(missing_docs)]`。
- 门禁：nightly 的 `rustdoc::missing_doc_code_examples` 不检查“定义在私有模块、经 `pub use` 导出”的项（2026-10-22 用最小 crate 复现），
  而三个独立 crate 都是这个布局，所以不能用它。改为 `tests/source/check.py` 新规则 `doc-examples`：`crates/*/src` 里每个公开的 fn、
  struct、enum、trait、const、type 与 `#[macro_export]` 宏，文档里要有 fenced 代码块（`test_support` 与测试模块除外）。名单
  `known/doc-examples.txt` 只降不升，`soma-slots` 必须为空。
- 门禁另加 `just doc-check`：三个独立 crate 的 `cargo doc --no-deps`，`RUSTDOCFLAGS="-D warnings"`，全 feature；doctest 由 `just test` 运行。
- `soma-tmux-ipc`（182 个公开项）与 `soma-runtime`（256 个）：这一轮给主入口补可运行示例（tmux-ipc：`MessageType`、`FrameHeader`
  编解码、一条消息的 encode/decode 往返；runtime：`Buffer`、`TurnQueue`、`Deadlines`、`build_current_thread`），其余登记在名单里。

## 3. 不变量

- 用户可见行为、resource probe 报告、USDT probe 名与参数（数值仍是 slot、generation）不变。
- key 的 `Ord` 与今天的 model key 相同；`SlotMap` 的复用顺序与遍历顺序不变。
- 测试只换入口：`X::from_parts(..)` 写法不变，`key.slot()` → `key.data().slot()`，删掉不再需要的 trait 导入；断言与数值不变。

## 4. 阶段

lead 先改 manifest 与 feature；一个 flip 波三张卡（文件不相交）：S1 `crates/soma-slots/**`；S2 `crates/soma-kernel/src/**`、`crates/soma-runtime/**`；
S3 其余 `src/**`。收口：全量门禁、probe 基线对比、新审查者。

## 5. 消费方重写（第二波）

用户（2026-10-22）：“你根据最新的soma-slot的使用和最佳实践，重写了src种的相关代码了吗”。第一波只做了 API 映射；消费方的包装层仍是
C 翻译留下的形状。lead 取证（同日）：

| 层 | 现状 | 问题 |
|---|---|---|
| `soma-runtime` `ResourceSlots<T>` | `SlotMap<ResourceId, T>` 外一层，五个方法逐个转发，只改名（`reserve`/`take`） | 零价值包装；它唯一的测试与 `slot_map::reuse_advances_generation_and_rejects_stale_keys` 断言相同 |
| `kernel::owners::Owners<K, T>` | `SlotMap<K, Box<T>>` 外一层，只把 `&Box<T>` 解成 `&T` | 去掉 `Box` 后即零价值包装；12 个 registry 在用 |
| 所有 owner 表与两处伴随存储里的 `Box<T>` | 文档写“保持地址稳定” | 仓库已无裸指针依赖地址（仅布局树调试打印与测试 `ptr::eq` 取地址）；无 trait 对象、无递归类型 |
| `PinnedOwners` | 包一张 `WindowOwners`，每个条目带用不到的 link 计数；pin 操作返回 `WindowUseError` | client、session、pane 的 pin 错误类型里有不可能出现的 `LinkOverflow`/`NoLink` 变体，名字也说的是 window |
| `WindowOwners` | link 与 pin 两套计数，四个方法各写一遍 checked 加减 | 同一规则写四遍 |

实体大小（`-Zprint-type-sizes`，soma-unit lib，2026-10-22）：`Client` 1480 B，`Window` 464，`Session` 272，`ClientFile` 216，
`ControlState` 208，`Pane` 200，`RunShellState` 136，其余 32–96 B。`PaneScreens`（560 B）、`PaneUi`（288 B）早已不装箱直接放在
`CompanionSlots` 里。表里的实体数是几十量级。Clippy 的 `vec_box` 对 4096 B 以下的 `Vec<Box<T>>` 就判定装箱多余；这里装箱只多一次分配、
一层间接，换不来任何东西。

决定：

1. **删 `ResourceSlots`**：`IoResources` 直接持有 `SlotMap<ResourceId, ResourceEntry>`，`reserve` → `insert`，`take` → `remove`。删去
   `io_resources/resource_slots.rs` 与它的测试（同一断言由 slot_map 的测试覆盖，lead 收口时核对）。
2. **owner 表一律按值存放**：`WindowOwners`、`PinnedOwners`、`CompanionSlots` 的使用方都不装箱；registry 接口随之按值收发
   （`insert_window(Window)`、`remove_client(..) -> Option<Client>`、`ReclaimedPane::owner: Pane` 等）。拒绝插入时把原值交回的
   `try_insert_*` 保留这一契约：`Err` 小于 128 B 时直接交回 `T`；`ClientFile`（216 B）触发 `clippy::result_large_err`，只在拒绝路径
   装箱交回 `Box<ClientFile>`。
3. **删 `Owners`**：12 个 registry 直接持有 `SlotMap<K, T>`（经 `crate::kernel::slots::SlotMap`）。`kernel::owners` 只剩带保留计数
   语义的两张表。
4. **`PinnedOwners` 拍平**：自己持有 `SlotMap<K, PinnedEntry<T>>`（`value`、`pins`），错误类型改为自己的
   `PinError { Missing, Overflow, NoPin }`；新条目仍从 pin 1 开始，`remove_unpinned` 仍返回 `Option<T>`。`WindowOwners`、`WindowUsage`、
   `WindowUseError`、`WindowRemoveError` 只给 window 用，名字不改。
5. **计数规则只写一遍**：`kernel/owners/use_count.rs` 里的私有 `increment`/`decrement`（返回 `Option<usize>`，不回绕），
   `WindowOwners` 的 link/pin 和 `PinnedOwners` 的 pin 都用它。

**修正（同日收口时）**：取证漏了一个地址的使用者。server 日志按 tmux 惯例用 `%p` 给 client 起名（`new client`、`client … IDENTIFY_*`、
`lost client`、`unref client`、`free client`），上游 `regress/wait-for-client-lost.sh` 从 `IDENTIFY_CLIENTPID` 行取地址，再找同一地址的
`free client` 行。按值存放时插入别的 client 会让表扩容搬家，该 case 失败（`_ref/tmp/verify-sl2`）。所以 `ClientRegistry` 在表内保留
`Box<Client>`，对外仍按值收发（`insert_client(Client)`、`remove_client(..) -> Option<Client>`，移出后不再打印地址）；单元测试
`client_address_survives_table_growth` 锁住这一点（变异证据在 `_ref/progress/slots-redesign/evidence/t-mutation-client-address-*.log`）。
其他 owner 表实体的地址不出现在日志或任何输出里，仍按值存放。

（上面这段修正在复审第 1 轮被证明不完整，结构修复见 §6。）

不变：用户可见行为、对象析构顺序（按值时值在原来释放 `Box` 的同一位置析构；显式 `drop(file)` 等顺序语句保留）、slot 复用与遍历顺序、
probe 报告、每个测试的断言与数值。

执行：一个 flip 波三张卡，按文件不相交切分：T1 `crates/soma-kernel/src/owners/**` 与 `crates/soma-runtime/src/io_resources/**`；T2 `crates/soma-mux/src/**`；
T3 其余 `src/**` 与 `benches/**`。收口同第一波。

## 6. 对象身份只有 key（复审第 1 轮，2026-10-22）

复审（Oracle，REJECT）证明 §5 的修正只关了一个触发点：除 client 外，choose-tree 用 session/winlink/pane 的地址当行身份
（`object_tag`，重建时按它恢复展开与标记），format job 与布局日志打印按值存放对象的地址，peer 日志打印的甚至是局部变量的地址
（add 与 remove 两行本来就对不上）。问题类：**用地址当身份，而值的存储会移动**。Rust 的值没有稳定地址，身份只能来自 key。

决定（结构修复，唯一事实源是 typed key）：

1. **key 能以 C `%p` 的形状打印**：`KeyData` 实现 `fmt::LowerHex`，打印打包值（`{:#x}` → `0x100000003`）；`key_type!` 为每个 key
   转发 `LowerHex`。C 版 `%p` 的值本无规定，使用者（上游 `wait-for-client-lost`、`cfg-client-free`、`cfg-client-lost-before-wait`、
   `cfg-load-once` 都按 `\S+` 匹配）只依赖“同一对象同一个 token”；key 在对象整个生命周期不变，且 slot 复用时代数不同，比地址更严格。
   日志形状不变，不是行为差异，不进 `DIFF.md`。可能为空的对象用 `kernel::log_key::LogKey(Option<K>)`，空时写 glibc 的 `(nil)`
   （取代 `command/target/find_state.rs` 的 `CPointer`）。
2. **日志一律打印 key**：client 的全部 `%p` 日志（含 `cmd_find_client`、`status interval`、命令队列名 `<…>`）、format job、
   peer（`PeerId`）、布局转储（回到 C 的 `%p type %u [parent %p] wp=%p` 形状：cell、父 cell、pane 都打印 key）。
3. **choose-tree 行身份是有类型的 `ObjectTag`**：`ui::mode::list` 的 `object_id: u64` 改为
   `enum ObjectTag { None, Session(SessionKey), WinLink(WinLinkKey), Pane(PaneKey), Client(ClientKey), Value(u64) }`；
   `Value` 给 buffer、customize 和测试的数值标签。删 `object_tag`。不同种类的 key 不会相撞；对象删除后 slot 复用也不会把旧行的展开/标记
   状态错给新对象（C 版在地址复用时会，属未定义的偶然）。`mode_tree_add` 的 debug 日志打印 `ObjectTag` 的 `Debug`（如 `Pane(3v1)`），
   C 版打印十进制 tag：该行只是诊断文本，没有上游用例或工具读取它，不进 `DIFF.md`（R4 裁定）。
4. **`Box<Client>` 例外撤销**：client 身份不再依赖地址，`ClientRegistry` 按值存放。
5. **结构性测试**：`tests/source/check.py` 新规则 `address-identity`：生产代码不得格式化指针（`:p`）、把指针转成整数（`.addr()`、
   `expose_provenance`、指针 `as usize`/`as u64`）。名单 `known/address-identity.txt` 只降不升，只收存储确实不动或只在一次调用内
   使用的：`Box<Job>` 的 job 日志、`Box` 里的命令队列项名、`screen_write_collect_trim` 一次调用内的指针、customize 里 `Box` 存放的
   选项项与静态选项定义。

同一轮另一个重新打开的类：**slot 存储外的零价值包装**。§5 删了 `Owners`、`ResourceSlots`，漏了 `RunShellRegistry`、`MonitorRegistry`
（转发 `SlotMap`）与 `PaneProcessRegistry`（转发 `CompanionSlots`）。删除，持有方直接持有表；结构性测试为 `check.py` 新规则
`slot-wrapper`：只有一个 slot 表字段（不含 `RefCell` 等借用边界）、所有方法都只是对它的单次转发调用的结构体即为发现，名单为空。

# 结构体字段封装计划

- 状态：**已完成**（2026-10-20，F0–F3 全部落地，`field-privacy` 名单清零；之后 P4 拆 crate 在此基础上完成）。原始授权：2026-10-20 用户要求并批准方向（“对所有的 struct 进行一轮大筛查，除了 pod 的结构，其他的 member 一律不准 pub 哪怕是 pub crate”；
  “开始你 lead 判定，然后分发 agent 来吧”）。lead 已完成 POD 判定（§2），按 §5 分波实施。
- 进度与证据：`_ref/progress/field-encapsulation/`（`README.md`、`exploration.md`、`evidence/`）。
- 与 P4 的关系：P4 拆 crate 时，跨 crate 读字段原本只能把字段改成 `pub`（`p4-crates.md` §4 “字段不跨 crate”）。本计划给字段的外部读写都换成方法，
  P4 的残量编译只需要把方法公开。本计划在单 crate 的 `soma-unit`（`tests/unit/`，可编译）上完成，再回到 P4-A2。

## 1. 规则

- 非 POD 结构体的所有字段都是私有的：不写 `pub`、`pub(crate)`、`pub(super)` 或 `pub(in …)`。定义文件（含其 `mod tests`）内直接访问字段，文件外一律走方法。
- POD 结构体的字段一律写成 `pub`，不出现受限可见性。
- 门禁：`tests/source/check.py` 的 `field-privacy` 规则（生产与测试代码一并检查）。POD 名单在 `tests/source/pod-structs.txt`，只能经 lead 审阅后增加；
  `known/field-privacy.txt` 是本计划的基线（326 条），只减不增，计划结束时为空。

## 2. POD 判定

POD 由 lead 读类型定义、它的 `impl` 与构造点逐个判定，脚本只负责列出候选与事后守门。同时满足以下条件才算 POD：

1. 字段之间相互独立，任意取值组合都合法；
2. 没有缓存、派生或计数类字段需要与其它字段保持一致；
3. 不持有需要显式释放的资源或凭据（描述符、`ClientPin` 一类），本身也不是身份或凭据 newtype；
4. 不是状态 owner、仓库、借用包、视图或执行上下文（`*State`、`*Store`、`*Borrow`、`*Context` 一律不算）；
5. 用法是“结构体字面量构造，然后读字段”：一次调用的输入记录、采样事实或返回结果、纯值、静态表行、脱离 owner 的交接载荷。

载荷里可以带凭据（如 `ModeFreed` 里的 `ClientPin`），凭据类型本身仍是封装的。拿不准的一律按非 POD 处理。

2026-10-20 判定（`_ref/progress/field-encapsulation/evidence/pod.tsv`，候选清单 `candidates.tsv` / `candidates-view.txt`）：带非私有字段的结构体共 326 个；
其中 **154 个判为 POD**（R1 输入记录、R2 采样事实或结果、R3 纯值、R4 静态表行、R5 交接载荷）；**172 个需要封装**，涉及 758 个字段。
判定时有争议的类型及裁定理由：

| 类型 | 裁定 | 理由 |
|---|---|---|
| `ClientPin`、`SourceFileKey`、`CopyJobKey`、`TreeContinuationKey`、`TermRegistration`、`JobReleased`、`TerminalStep` | 封装 | 凭据或一次性授权，不可伪造 |
| `FileStream`、`InputTerminator`、`WriteSequence`、`PeerId`、`ModeId`、`TreeNodeId`、`InputRequestId`、`PaneBufferOffset`、`TimeLocale`、`ModePane` | 封装 | 身份或有值域的 newtype |
| `SortCriteria`、`FlagRules`、`ParseTree`、`ParseCommand`、`DataFact`、`NativeResourceSnapshot`、`CommandPromptState` | 封装 | 字段间有不变量（排序周期、派生位掩码、arena 区间、单调偏移、派生计数、索引） |
| `Line`、`PackedCell`、`ExtendedCell`、`Utf8Char` | 封装 | 存储表示 |
| `Pty`、`FileCompletion`、`PreparedCommand` | 封装 | 持有需要释放的资源或 pin |
| `AlertRule`、`InputTransition`、`WindowModeDescriptor`、`RegisteredCommand`、`TreeSwap`、`ReleasedMode`、`ExitedMode`、`SwitchItem`、`TreeDrawLayout`、`BufferModeItem` | 封装 | 已有私有字段，作者已选择封装，补齐 |
| `LogValue`、`LogBytes` | 封装 | 日志宏跨 crate 构造，改为宏调用 `const fn new` |
| `OptionDef`、`CommandSpec`、`ArgumentParseSpec`、`BuiltinEntry`、`TreeModeCallbacks`、按键表三行 | POD | 静态表行，数百处结构体字面量构造 |
| `Style`、`Cell`、`MouseEvent` | POD | tmux 值结构，字段逐个被解析器写入，任意组合合法 |

## 3. 方法命名（用户规定）

| 意图 | 方法 |
|---|---|
| 借用字段 | `y(&self) -> &T` |
| 可变借用 | `y_mut(&mut self) -> &mut T` |
| 取走 Default 字段，留默认值 | `take_y(&mut self) -> T` |
| 取走 optional 字段，留 None | `take_y(&mut self) -> Option<T>` |
| 换值并返回旧值 | `replace_y(&mut self, v: T) -> T` |
| 换值丢旧值 | `set_y(&mut self, v: T)` |
| 按 key 删，可能不存在 | `remove_y(&mut self, k: &K) -> Option<V>` |
| 按 index 删，保序 | `remove_y(&mut self, i: usize) -> T`（或 `Option<T>` 不 panic） |
| 删末尾 | `pop_y(&mut self) -> Option<T>` |
| 批量/区间取走 | `drain_y(&mut self, r: R) -> impl Iterator<Item = T>` |
| 边界切分 | `split_y_off(&mut self, at: usize) -> Collection` |
| 两处互换 | `swap_y(&mut self, other: &mut T)` 或领域名 |
| 消耗包装取内层 | `into_inner(self) -> T` |
| 交出裸内存组件 | `into_raw_parts(self) -> (ptr, len, cap)` |

字段类型带来的落地细则（不改变上表的语义）：

- 引用字段 `&'a T`（借用包、视图）：`y(&self) -> &'a T`，返回存着的那份借用。若返回 `&&'a T`，生命周期会被绑到临时的包上。
- `Copy` 字段：`y(&self) -> T`，按值返回，这就是“借用字段”在 `Copy` 类型上的写法（std 的 `len()`、`get()` 同理），避免调用方到处写 `*x.y()`。
- `Cell<T>` 字段：`y(&self) -> T` 与 `set_y(&self, v: T)`，需要时加 `replace_y(&self, v)`、`take_y(&self)`；`RefCell<T>` 字段：`y(&self) -> Ref<'_, T>` 与 `y_mut(&self) -> RefMut<'_, T>`。
- 元组结构体：单字段用 `into_inner(self)`；多字段按成员角色命名读方法。
- 定义文件外的结构体字面量构造：`new(...)`，参数按字段声明顺序，最多 7 个；超过 7 个时停下报告，由 lead 设计构造方式。
- 定义文件外的解构：`into_parts(self) -> (A, B, …)`。
- 构造（2026-10-20 F1 停线后补）：类型自己的固定初值（`Running`、`0`、空集合、`None`、`Default`）在 `new` 里给，不由调用方传；调用方提供的值不超过 7 个时作为
  `new` 的参数，超过 7 个时定义 POD 输入记录 `<Type>Init`（R1，列入 POD 名单）并 `new(init)`；调用方手里已有承载这些值的输入记录（`ModeCommandArgs`、
  `MenuDisplayOptions` 一类）时直接传那个记录。测试在别的文件里手工拼另一个类型的内部结构时，把这些测试挪回定义文件的 `mod tests`。
- 单字段元组需要借用内层时，按内层角色命名读方法（`QueueItemBatch::items()`/`items_mut()`）；`RefCell` 字段有 `try_borrow_mut` 一类的可失败借用时加
  `try_y_mut(&self)`；`Rc`/`Arc` 字段的调用方需要共享所有权、而 `y` 已被借用方法占用时，用 `shared_y(&self) -> Rc<T>` 返回克隆。
- 调用方把若干字段原样交给同一类型的另一个方法（`data.menu.key(&mut data.choice, data.flags, …)`）时，不逐个暴露字段，改为该类型的一个方法完成这次组合。
- 只为文件外实际存在的访问加方法，不预先补齐整套；每个新方法写一行 `///`（`doc-gap` 规则）。方法放在类型唯一的 inherent `impl` 块里（`impl-placement` 规则）。
  有调用方在其它上下文（另一个 `src/<ctx>/`）时，方法写 `pub`，否则写 `pub(crate)`。
- 把 `_mut` 访问器换成领域方法（让 owner 自己完成多步修改）不在本计划内，另行立项。

## 4. 借用包与视图（lead 设计段）

由 app 统一构造、字段多达 20 个的类型单独设计，不进入机械卡：`ClientBorrow`、`CommandBorrow`、`ControlBorrow`、`EventsBorrow`、`MonitorBorrow`、
`FormatBorrow`、`MuxBorrow`、`ServerBorrow`、`UiBorrow`、`ModeBorrow`、`PromptBorrow`、`InputBorrow`、`WriterBorrow`、`VisibleScreens`、`TtyKeys`、`BufferUseCase`、`TerminalInput`。
设计时一并处理 P4 §8 的重复内嵌：每个包只持本上下文的仓库和一份下层包，构造函数的参数因此控制在 7 个以内，下层仓库通过投影方法（如 `mux()`）取得。
定稿见 [F3 设计](../_ref/progress/field-encapsulation/f3-design.md)（2026-10-20）：主干 `Mux < Client < Format < Monitor < Events < Ui < Server < Command`，每个包持一份前驱包；
可推导值不存；旁支包由最低能凑齐输入的主干包现建；参数超过 7 个的用 POD `XInit`。

## 5. 实施

| 波 | 内容 | 执行 | 卡的切法 | 退出条件 |
|---|---|---|---|---|
| F0 | 候选普查、POD 判定、`field-privacy` 规则与基线、本计划 | lead | — | 已完成（2026-10-20） |
| F1 | 定义文件：非 POD 字段改为私有、POD 字段改为 `pub`；读 `soma-unit` 的 E0616/E0451 报错点，在定义文件里按 §3 补方法；不改调用点 | implementer，flip 波 | 按定义文件，每卡 ≤150 点（字段数 ×2 + POD 字段数） | 每卡自己文件内 0 新错误 |
| F2 | 调用点：按编译器剩余的私有字段错误，把字段访问改写为 F1 加好的方法 | implementer，flip 波 | 按调用点文件，每卡 ≤150 处 | `soma-unit` 编译通过；缺的方法由 lead 补 |
| F3 | 借用包与视图（§4） | lead 设计，implementer 落地 | 按包 | 同上 |
| F4 | 收口：`field-privacy` 名单为空；fmt、lint、test、probe、`verify` | lead | — | 全部通过 |

F1、F2 期间整棵树不可编译，按 flip 波模板执行。验证以 `soma-unit`（整棵树作为单 crate）为准；拆分后的各上下文 crate 由 P4-A2 处理。

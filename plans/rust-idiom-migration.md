# Soma：C2Rust 翻译代码的渐进式 Rust 惯用化重构计划（v2）

状态：**已完成**（2026-10-03，B0–B14、F1–F4 全部勾选，见 `_ref/progress/rust-idiom-migration/README.md`）。v2 计划替代 v1（32 个工作包版本）的 Wave C–G，已获用户确认。
v1 的 Task 1 已验收，证据保留在
`_ref/progress/rust-idiom-migration/evidence/task-1/20260917-execution-scope/`，不改写。

## TL;DR

目标：把 `src/` 中 C2Rust 翻译出的 C 形态代码——C 结构体、函数指针表、union、侵入式容器、
全局可变状态、`create/free` 手工生命周期、`char *` 字符串、整数错误码和 libc 调用——
**原地、渐进地**重构为 Rust 原生的数据模型与框架：强类型、所有权与 RAII、几乎无 unsafe，
同时保持固定 tmux 的用户可见行为。

方法：不写并行的新实现，不做 greenfield 重写。所有工作都由一组**小的、保持行为不变的重构手法**
（M1–M13）组合完成；每一步都能编译、通过定向测试、单独提交。

组织：以**文件**为工作单元，以**类型依赖**决定顺序。

- **类型切片**：改一个类型的表示，范围是它的定义文件加上消费方的机械调整，串行推进。
- **文件切片**：对单个文件做所有依赖已就绪的本地重构，可以并行推进。
- 每个文件最多过两遍：依赖满足时先做本地清理，全局状态和对象图转换完成后做签名收口。

顺序：B0–B14 共 15 个批次，由内向外推进：基础设施 → 终端值类型 → 终端存储与 IO → 配置 →
命令 → UI 框架 → format → mux 对象图 → app 根与全局状态 → 事件/control/process →
全仓签名收口 → libc 清零 → 治理收尾。

进度用逐文件台账和 C 痕迹统计跟踪，统计数字只减不增（棘轮）。

## 1. 背景与现状

### 1.1 与 v1 计划的关系

v1 规定类型收敛阶段“保留 C 名称、字段顺序、初始化/释放方式，不同时改算法”，
并把 `libc_bindings.rs` 作为长期系统边界、不以“几乎无 unsafe”为目标。v2 做三处修改：

1. 结构、命名和内部表示可以演进，约束只保留用户可见行为、资源安全和来源可追溯。
2. 终态移除 `libc_bindings.rs` 和应用自身的 libc 声明；系统能力经 std、Tokio、rustix/nix 访问。
3. 终态 `unsafe_code = "deny"`，剩余 unsafe 限定在一个经审计的 OS 边界模块。

v1 的验证分层（V0–V6）、验证纪律、证据路径约定和提交策略在 v2 中保留并调整。

### 1.2 v1 之后已经发生的变化（HEAD `94b196d`）

以下为本计划编写时从源码与 git 历史直接核对的事实：

- 翻译模块已按域分组为 `app/ command/ config/ control/ environment/ events/ format/ ipc/ mux/
  platform/ process/ runtime/ terminal/ ui/`；`lib.rs` 私有挂载各域，只公开 `pub fn run()`。
- `staticlib` 产物已删除，`crate-type = ["rlib"]`。
- RB-tree 侵入式索引已替换为 BTreeMap 支撑的 registry；`platform/cstr_key.rs` 统一了按字节排序的 C 字符串 key。
- `mux/model.rs` 已有 `ModelRegistry` 和 `NonZeroU64` 类型化 key，`app/core.rs` 已有 `CoreState`，
  它们是 B9/B10 的起点。
- `runtime/`、`ipc/`、`terminal/terminfo/` 基本已是 Rust 原生实现。
- `tests/layout_consistency.rs` 和 `tests/fixtures/module-boundaries.tsv` 当前不存在；v1 中引用它们的步骤作废。
- v1 进度账本停在 Task 1，未记录上述变化；v1 的 Task 2（行为基线）未执行。

### 1.3 基线统计（2026-09-26，HEAD `94b196d`，`src/` 共约 21.4 万行）

| 指标 | 数量 | 说明 |
|---|---|---|
| `unsafe` 关键字 | 约 6,990 | terminal 1531、ui 1356、command 866、mux 759、app 735、format 607 |
| `unsafe fn` | 1,732 | |
| `#[unsafe(no_mangle)]` | 1,172 | 应用自身导出 |
| 对本 crate 函数的 foreign 声明 | 775 | 位于各文件 `unsafe extern "C"` 块，不含 `libc_bindings.rs` |
| extern static 声明 | 73 | 同上 |
| `static mut` | 549 | terminal 160、command 131、ui 70、app 63、config 51 |
| `repr(C)` | 330 | |
| `C2Rust_Unnamed` 引用 | 2,797 | config 1389、terminal 747 |
| C 变参函数定义 | 109 | 以日志和格式化 helper 为主 |
| `*_free` 函数定义 / `*_create/_new/_init` | 74 / 62 | |
| malloc/free 族调用 | 约 2,350 | |
| `as *mut` / `as *const` 转换 | 约 12,700 | |
| `c_char` 出现次数 | 约 17,300 | |
| `libc_bindings.rs` 声明函数 | 196 | 另有 13 个 compat 模块；`build.rs` 链接 `m`、`resolv` |

这些数字由 B0 的统计脚本重新生成，作为棘轮起点；上表只用于说明规模。

## 2. 终态

### 2.1 必须成立

1. **数据模型**：应用类型都是 Rust 原生结构——字段为拥有型或 ID，标志为 bitflags 或 enum，
   变体为带数据的 enum，没有 `repr(C)` 壳、union、`C2Rust_Unnamed`、裸指针字段。
2. **框架**：命令注册表、窗口模式、mode tree、事件与通知、IPC 消息都用 trait、enum 或 `fn` 表表达，
   不再是 `Option<unsafe extern "C" fn>` 函数指针表加 `void *` 数据。
3. **所有权**：对象由 registry 或父对象拥有，释放由 `Drop` 完成；跨对象引用用类型化 ID；
   没有 `*_free` 手工配对、引用计数整数和回指指针。
4. **状态**：没有 `static mut`；角色状态由 `Server`/`Client` 等结构持有并显式传递；
   不可变表为 `static`/`const`。
5. **错误**：可失败操作返回 `Result<_, 领域错误 enum>`；用户可见的错误文本与退出码保持不变。
6. **字符串**：数据为原始字节（`Vec<u8>`/`BString`/`&[u8]`），`CString`/`CStr` 只出现在 OS 边界。
7. **调用路径**：应用内部零 `no_mangle`、零 foreign 声明、零 C 变参。
8. **OS 边界**：删除 `libc_bindings.rs`、OS 类 compat 模块和 `build.rs` 链接；
   系统调用经 std、Tokio、rustix/nix 等 typed API。经 D5 决策保留的窄 wrapper 单独列出。
9. **unsafe**：`Cargo.toml` 设 `unsafe_code = "deny"`；剩余 unsafe 只在 `platform::os`（名称在 B13 确定）
   和经批准的少数位置，每处有 `// SAFETY:`，总数目标少于 30 处。
10. **治理**：删除 `lib.rs` 的全局宽 allow；`c_variadic`、`extern_types` 特性和 `c2rust-bitfields` 依赖删除；
    `allocator_api` 按 D7 处理；`cargo fmt --check` 和 `clippy -D warnings` 通过。
11. **命名**：类型和函数使用 Rust 命名（`window_pane` → `Pane`）。

### 2.2 不做

- 不增加 AI、插件、远程服务或任何新产品功能。
- 不改变 CLI、选项/格式语义、control mode 协议、按键、错误文本、退出码、终端行为；
  确需改变的只能经 `DIFF.md` 登记并取得授权。
- 不做 greenfield 重写，不长期维护两套实现。
- 不默认改成多线程、actor、全 async 或 `Arc<Mutex<_>>`；保持当前单线程角色驱动模型。
- 不宣称未测得的性能收益；性能预算与历史 FAIL 不因本计划改写。
- 不修改 `_ref/code/tmux/` 参考检出和已归档证据。
- 不为拆循环建立全局 `types`/`shared` 模块；是否拆 crate 在 B14 按收益决定，默认不拆。

## 3. 方法论

### 3.1 原则

1. **每步保持行为**：一次提交只做一个手法作用于一个类型、字段族或函数族；结束时编译通过、定向测试通过。
2. **先封装，再换表示**：先让跨文件访问都经过方法，再在方法内部替换数据表示，调用方不必反复改。
3. **safe 由内向外传播**：函数只有在参数类型和被调函数都已 safe 时才能去掉 `unsafe`，
   所以顺序是值类型 → 容器 → 带生命周期的对象 → 框架 → 全局状态。
4. **算法原则上不动**：只改表示、所有权和接口。确需改算法时，先补定向测试或差分测试（§5.3）。
5. **分配器不混用**：同一类型的分配、使用、释放一起切换；calloc 分配的对象不得嵌入需要 Drop 的字段。
6. **适配器必须退休**：新旧接口并存的适配器登记在适配器账本（§4.3），写明消费者和删除条件。
7. **字节优先**：终端、环境、参数、缓冲区数据按原始字节处理；不得用 `String` 或 lossy UTF-8 掩盖合法输入差异。
8. **不顺手扩大范围**：消费方只做编译所需的最小修改，其他清理留给该文件自己的文件切片。
9. **测试与实现同文件**：单元测试写在被测文件末尾唯一的 `#[cfg(test)] mod tests` 中，
   多组测试用其内部子模块区分；不再新增 `*_tests.rs` 独立文件或 `#[path]` 挂载（2026-09-26 已全部并回）。
10. **性能属性**：极短的叶子函数（单个表达式、`match` 映射、字段访问、谓词、一行构造）标
    `#[inline]`；含循环、状态机或较长函数体的函数（如解析/编码主体）不标，交给 LLVM 判断；
    `#[inline(always)]` 必须有 profile 证据（见 [性能工程指南](../docs/perf.md)）。
    错误、日志、致命退出等冷路径标 `#[cold]`，需要把格式化等
    大块代码挤出调用点时再加 `#[inline(never)]`；返回值不应被忽略的纯函数与构造函数标 `#[must_use]`
    （`Result` 已自带，无需重复）；表查找优先 `const` 表，避免逐字节线性搜索。
11. **不用 errno 传错**：Rust 路径的失败一律用 `Result<_, E>`（`nix::errno::Errno`、`io::Error` 或领域
    错误类型）返回；Soma 代码不写 `errno`（含 `Errno::set_raw`），也不在调用链中途读它。只有紧接在失败的
    libc 调用之后，用 `Errno::last()`/`io::Error::last_os_error()` 读一次并转为值。`fatal!` 显式接收错误值。
    尚未迁移的 C 形态调用点（`*__errno_location()` 读写、C 变参 `fatal`）随所在文件的切片改掉；
    若 C 形态适配器仍需向未迁移消费者写 `errno`，先确认确有消费者，没有就直接不写。
12. **转换走标准 trait**：新旧表示之间、原始整数/字节与领域类型之间的转换优先实现 `From`/`TryFrom`
    （调用处用 `.into()`/`try_into()`/`?`），默认值与零初始化用 `Default`（能 `#[derive]` 就 derive），
    解析与打印分别考虑 `FromStr`/`TryFrom<&[u8]>` 与 `Display`；不为每个方向手写 `xxx_to_yyy`/`xxx_init`
    函数。有损或可失败的转换只能用 `TryFrom` 或具名方法，不得藏进 `From`。
13. **命名可读**：重构或重写时，新的或改写的类型、字段、函数、变量、参数用完整的领域词，不用 C 风格缩写
    （`wp`/`wl`/`gc`/`ud`/`ctx`/`p`/`cp`/`n` 之类改为 `pane`/`winlink`/`cell`/`character`/`writer`…）；
    惯用的极短作用域名（闭包参数、`i` 这类循环下标）与业界通用缩写（`fd`、`utf8`、`rgb`、`tty`）除外。
    只改本切片触及的代码，不为改名扩大范围；保留的 C 函数名随 M13 改名。
14. **清理 `wrapping_*`**（2026-09-26 用户决定）：C2Rust 把每个无符号运算都译成 `wrapping_*`，严重妨碍阅读。
    文件切片逐处按语义改写：值有上界（坐标、尺寸、计数、索引）时改回 `+ - * /`；确实依赖回绕的（哈希、序号、
    刻意的模运算）保留 `wrapping_*` 并注释原因；`x.wrapping_sub(1)` 当哨兵或倒序循环的写法改为 range/迭代器、
    `checked_*`/`saturating_*` 或 `Option`，行为须与 C 相同；来自外部输入（转义序列参数、选项数值、协议字段）的
    运算用 `checked_*` 并按 C 的截断/回绕规则显式处理。dev/test 保留 overflow-checks 作为安全网，release 不变。
    不做全仓机械替换；B0–B2、B4 已完成第一遍的文件由专门的清理切片补做。
    判定顺序（2026-09-27 用户纠正后补充）：① 能证明有上界 → 普通运算符；② 回绕来自哨兵、零尺寸等状态 → 在
    **生产方**改为 `Option`/提前返回，使用方随之写普通运算；③ 既证明不了上界、生产方又不在本切片 → 保留
    `wrapping_*` 并注释原因。**禁止伪装回绕**：扩宽到 `i64` 再 `rem_euclid(1 << 32)`、`try_from` 失败后再截断、
    扩宽后 `as u32` 截回等写法与 `wrapping_*` 语义相同但更难读，一律不用。目标是可读性，不是 `wrapping_` 计数。
15. **Rust 原生标量类型**（2026-09-26 用户决定）：C 的标量类型全部改为 Rust 原生写法。C2Rust 留下的
    `c_int`/`u_int`/`c_ulong`/`u_longlong`/`size_t`/`u_char`/`uint64_t` 等整数别名、`c_char`、`c_double`/`c_float`、
    `time_t`/`pid_t`/`mode_t`/`off_t` 等系统标量，以及随之而来的 `as` 来回转换，在 Rust 路径上改为按语义选定的
    原生类型：浮点用 `f64`/`f32`；字节串中的字节用 `u8`（`c_char` 只留在 `CStr`/C 调用边界），Unicode 码点用 `char`；
    进程号、文件模式等优先用已有依赖的 typed 类型（如 `nix::unistd::Pid`、`nix::sys::stat::Mode`），否则用对应宽度的
    原生整数（`time_t` → `i64`）；真/假值用 `bool`。整数按语义选择：
    下标、长度、容量用 `usize`；坐标与尺寸用 `u32`（与 tmux 的 `u_int` 同宽）；字节用 `u8`；按键、时间、ID 等
    固定宽度值用 `u64`/`u32`/`u16`/`u8`；有负值语义的用对应有符号原生类型：偏移与增量（pane/popup 偏移、
    相对移动、resize 增量）用 `i32`，下标差或指针距离用 `isize`，时间差、大范围有符号数用 `i64`，协议里定宽的
    有符号字段用 `i8`/`i16`；哨兵值 -1 改 `Option`；布尔标志用 `bool`。
    遍历集合用迭代器（`for flag in flags`、`.iter().enumerate()`），不写 `i = 0 as c_ulong; while (i as usize) < len`。
    C ABI 边界（libc/ioctl/termios 调用、`#[repr(C)]` 结构、`libc_bindings.rs`）保留 C 类型，只在边界一处转换；
    会截断或改变符号的转换用 `TryFrom`/显式规则（原则 12），不用 `as` 静默处理。与原则 14 同一遍按文件执行，
    不做全仓机械替换；已完成第一遍的文件在对应清理切片中补做。
16. **面向对象的 Rust 惯用写法**（2026-09-29 用户决定：“代码中很多还是过程式代码，你可以抽象改写成更加 oop，
    符合 rust style idioms best practice 的，并且记得我们之前的命名规则和 rust 的命名规则”）：
    - 行为跟着数据走：首参是某个对象（转换为引用后）的函数改为该类型 `impl` 里的方法，去掉类型前缀
      （`window_pane_set_mode(pane, ..)` → `pane.set_mode(..)`，`session_has(session, window)` → `session.has(window)`）；
      读自身字段的用 `&self`，只改自身的用 `&mut self`；跨多个对象的编排放到拥有这些对象的一方
      （`ModelRegistry`、`CommandState`、`CoreState`、`CmdCtx`/`ModeCtx`），不另建 `xxx_utils` 自由函数。
    - 构造用 `new`/`with_*`/`Default`，转换用 `From`/`TryFrom`/`as_*`/`to_*`/`into_*`（原则 12），打印用 `Display`，
      遍历用返回 `impl Iterator` 的方法代替 `*_first`/`*_next`，清理用 `Drop`/RAII 代替成对的 `*_free`/`*_destroy`，
      失败用领域错误 `enum` 加 `Result`，状态用 `enum` 代替整数标志组合。
    - 命名同时满足原则 13（完整领域词）与 Rust 惯例（RFC 430）：类型、trait、枚举变体 `UpperCamelCase`
      （`window_pane` → `Pane`，`winlink` → `WinLink`，`cmd_find_state` → `FindState`），函数、方法、变量、模块
      `snake_case`，常量 `SCREAMING_SNAKE_CASE`；getter 不加 `get_`，谓词用 `is_`/`has_`，转换遵循
      `as_`/`to_`/`into_` 约定。
    - 抽象要落在真实的多态或重复上：优先固有 `impl` 与标准库 trait；只有多个实现（如 window mode、tree mode
      描述符）才定义自有 trait，不为单一实现建 trait 层次、泛型框架或 builder。
    - 执行方式：方法化随 B12 各步骤与函数体波进行，函数在签名改为引用/ID 的同一步移入 `impl`；类型改名（M13）
      是纯改名步骤，在无并发编辑的窗口由单一 owner 批量完成，与表示变化分开。

### 3.2 两种切片

| | 类型切片（`Bn.Tm`） | 文件切片（`Bn.Fm`） |
|---|---|---|
| 范围 | 一个类型（或一个最小可编译的类型族）的定义文件，加上所有消费方 | 单个文件；超过 3,000 行的按函数组拆成若干段 |
| 内容 | 对该类型施加 M1/M3/M4/M5/M6/M7/M13 | 文件内所有依赖已就绪的工作：私有结构体、本地 `static mut`、M2/M9/M10/M11/M12、日志宏迁移、foreign 声明改 `use` |
| 消费方 | 只做机械修改 | 不涉及其他文件，文件私有接口除外 |
| 并发 | 串行，消费方分布广，并发会冲突 | 可以并行，不同文件互不影响 |
| 验收 | `cargo check`，受影响类型的单元测试，批次指定的定向 case | `cargo check`，文件对应的单元测试，文件行为相关的定向 case |

节奏：一个类型切片合入后，一批文件解锁，并行执行这批文件切片，然后进入下一个类型切片。

### 3.3 文件两遍模型

- **第一遍（本地清理）**：文件依赖的值类型与容器已转换时执行。本遍完成文件私有的一切 Rust 化，
  但参数仍可能是 `*mut client`、`*mut session`、`*mut cmdq_item` 等尚未转换的对象指针。
  unsafe 随做随清（用户要求，不等 B12）：任何切片不得使所触及文件的 `unsafe` 计数上升（纯搬移的逐文件转移
  仅限同组内、组合计不升，切片结束时拥有范围合计必须下降；用户 2026-09-30 "你记住最重要清理掉就行，按照你的规划来"）；函数体已不含
  unsafe 操作的函数去掉 `unsafe`（仅 Rust 调用的同时去掉 `extern "C"`/`no_mangle`）；访问器方法在函数体允许时为
  safe `fn`，单次 registry 查询用带 `// SAFETY:` 的 `unsafe` 块。签名收口也随做随收（用户要求）：所改函数在
  借用期间无别名读写时参数改 `&T`/`&mut T`，裸指针只在来源处转换一次；第二遍只处理此前未触及的代码。
- **第二遍（签名收口，B12）**：对象图（B9）和根状态（B10）转换完成后执行。
  对象指针参数改为 `&mut Server` 加 ID 或借用，`unsafe fn` 改 `fn`，文件加 `#![deny(unsafe_code)]`。
- 纯值类型文件、`runtime/`、`ipc/` 等不依赖对象图的文件，第一遍即可完成，第二遍记为 `n/a`。

### 3.4 C 形态 → Rust 形态对照

| C 形态 | Rust 形态 |
|---|---|
| `flags: c_int` 加 `#define` 常量 | `bitflags` 类型；互斥状态用 enum；单一布尔用 `bool` |
| `union` 加外部类型标记 | 带数据的 enum（`OptionValue`、`ArgValue`、`Colour`） |
| 函数指针表加 `void *data` | trait（`WindowMode`、`TreeItem`）；命令注册表用 safe `fn` 表 |
| 回指指针 `wp->window`、`wl->session` | 类型化 ID，经 registry 查找 |
| 侵入式链表/树、`references: c_int` | registry 持有对象，关系用 `Vec<Id>`/`BTreeMap`；引用计数由关系计算 |
| `*_create` / `*_free` 配对 | 构造函数加 `Drop`；子资源作为字段随父对象释放 |
| `char *`、`[c_char; N]`、`argc/argv` | `Vec<u8>`/`BString`、`PathBuf`/`OsString`、`Vec<CString>` 仅限 exec 边界 |
| 返回 `int` 加 `char **cause` | `Result<T, 领域错误>` |
| 出参 `*mut T` | 返回值、元组或 `Option` |
| `CMD_RETURN_*` 与续执行 | `enum CmdFlow`，队列状态机显式表达 |
| `static mut` 全局 | 角色状态结构的字段；不可变表为 `static`/`const` |
| `timeval`、`time_t` | `Instant`、`SystemTime`、`Duration` |
| C 变参日志与 `xasprintf` | `log_debug!` 等宏，`write!` 到 `Vec<u8>` |
| 下标/指针偏移循环 | slice、迭代器、`chunks`、`windows` |
| yacc 语义值 union `YYSTYPE` | enum 语义值；是否改成递归下降见 D3 |

### 3.5 重构手法目录

每个手法都能单独提交。“前提”不满足时不得执行，应先完成前提所需的其他手法。

**M1 分配器翻转**

- 目的：让类型的内存由 Rust 分配器管理，从而允许加入需要 Drop 的字段。
- 前提：找全该类型的全部分配点和释放点，包括错误路径和 `Box::into_raw` 已有位置。
- 步骤：为类型实现 `Default`（等价于零初始化）；`xcalloc(1, size_of::<T>())` 改为
  `Box::into_raw(Box::new(T::default()))`；对应的 `free` 改为 `drop(Box::from_raw(p))`；其他代码不动。
- 验证：该类型的创建/销毁测试；allocation/ownership 测试；resource probe 适用时运行。
- 禁止：同时修改字段或算法；让部分分配点走 Box、部分仍走 calloc。

**M2 字段升级**

- 目的：把单个字段的 C 类型换成 Rust 类型。
- 前提：新类型需要 Drop 时，所属类型已完成 M1；字段的跨文件访问已经过 M3 封装，或消费方可一并机械修改。
- 常见替换：`*mut c_char` → `Option<BString>` 或 `Vec<u8>`；布尔 `c_int` → `bool`；
  `flags: c_int` → bitflags（先经 `.bits()` 过渡，再改掉按位运算）；`timeval` → `Instant`；
  `argc/argv` → `Vec<CString>`；`fd: c_int` → `OwnedFd` 或已有 endpoint handle。
- 验证：受影响行为的定向测试；原始字节与 NUL 语义用例。

**M3 封装字段**

- 目的：让类型的表示可以替换。
- 步骤：为跨文件读写的字段增加命名方法（getter 取 `&self`，只写本对象字段的 setter 取 `&mut self`；
  带跨对象副作用的操作在签名收口前保持接收裸指针的函数，避免 `&mut self` 跨越可能重入同一对象的调用）
  或只读 view；逐文件替换直接字段访问；最后把字段设为私有。
- 前提：无。可在任何批次提前执行。

**M4 union 改 enum**

- 前提：M3 已把 union 的读写集中到方法中。
- 步骤：在方法内部把 union 加类型标记替换为 enum；方法签名不变；随后在文件切片中逐步让调用方直接使用 enum。

**M5 函数指针表改 trait**

- 步骤：
  1. 定义 trait，方法与原函数指针一一对应，参数用当时已经可用的最安全类型。
  2. 编写 `LegacyXxx` 适配器，为旧函数指针表实现该 trait，登记到适配器账本。
  3. 分发点改为调用 trait 方法。
  4. 逐个实现改成直接 `impl` trait，`void *data` 换成具体结构体。
  5. 最后一个实现迁移后删除适配器和旧表类型。
- 验证：每迁移一个实现，运行该实现对应的用户路径。

**M6 回指改 ID**

- 前提：目标对象已在 registry 中登记并有类型化 ID。
- 步骤：增加 ID 字段；按文件分批把指针解引用改为 registry 查找；删除指针字段。
- 禁止：为绕过借用规则在查找后长期持有 `&mut`；重入路径必须在调用后重新查找。

**M7 free 改 Drop**

- 前提：M1 完成，且所有字段已是拥有型或 ID。
- 步骤：`*_free` 函数体移入 `Drop`；调用点改为 `drop` 或自然离开作用域；删除 `*_free`。
- 验证：销毁顺序与原 C 一致的场景测试；事件、回调、job 在销毁中的行为测试。

**M8 全局变量改状态字段**

- 步骤：把 `static mut X` 移入 `CoreState` 或对应角色状态；调用链上已有上下文的直接访问字段；
  尚无上下文的调用点使用登记过的过渡访问函数，B10/B12 退休。
- 禁止：用新的全局 `thread_local!` 加 `RefCell` 单例替换原全局变量。
- 只读表直接改为 `static`/`const`，不需要状态结构。

**M9 错误码改 Result**

- 步骤：函数返回 `Result<T, E>`；原错误文本作为 `E` 的 Display，文本保持不变；调用方逐层改为 `?` 或显式匹配。

**M10 出参改返回值**

- 步骤：`*mut T` 出参改为返回值、元组或 `Option`；每次只改一个函数及其调用点。

**M11 局部惯用化**

- 内容：下标循环改迭代器；`strcmp/strlen/memcpy` 等在数据已转为 Rust 类型后改为 slice 操作；
  `xasprintf/xsnprintf` 改为 `write!`；C 变参日志调用改为宏。
- 前提：相关数据已是 Rust 类型。

**M12 签名去 unsafe**

- 前提：参数都是引用、ID 或拥有型值；函数体内没有 unsafe 操作，或剩余操作可封装进已有安全抽象。
- 步骤：`unsafe fn` 改 `fn`，删除调用方多余的 `unsafe` 块。

**M13 改名**

- 前提：类型或函数已完成转换。
- 步骤：用 LSP rename 改为 Rust 命名；与表示变化分开提交。

### 3.6 过渡适配器规则

- 允许的适配器：M5 的 `LegacyXxx`、M8 的过渡访问函数、类型切片期间保持旧签名的薄包装。
- 每个适配器在账本中记录：名称、位置、引入切片、现存消费者、负责删除的切片、删除条件。
- 适配器只做表示或调用接线，不得持有第二份业务状态。
- 批次出口要求：本批次引入且约定本批次退休的适配器已删除。

## 4. 进度跟踪

### 4.1 C 痕迹统计脚本

B0 新增 `_ref/script/c-trace-census.sh`，对 `src/` 逐文件输出下列指标，并给出按域与全仓的汇总：

- `unsafe` 关键字、`unsafe fn`、`unsafe` 块；
- `no_mangle`、foreign 声明（函数/静态/类型）、C 变参定义；
- `static mut`、`repr(C)`、`union`、`C2Rust_Unnamed`；
- 裸指针字段（结构体内 `*mut`/`*const` 字段）、`*_free` 函数定义；
- `c_char`、`libc_bindings` 引用。

脚本要求：固定 grep 模式写在脚本内并注释含义；输出 TSV；记录源码 HEAD 与 dirty 状态；带阶段日志，失败时指出阶段。

### 4.2 逐文件台账

`_ref/progress/rust-idiom-migration/file-ledger.tsv`，每个 `src/**/*.rs` 一行：

| 列 | 含义 |
|---|---|
| `file` | 相对 `src/` 的路径 |
| `loc` | 行数 |
| `batch` | 所属批次（附录 A） |
| `pass1` / `pass2` | `todo` / `doing` / `done` / `n/a` |
| `unsafe` / `static_mut` / `raw_ptr_fields` / `free_fns` / `foreign_decls` | 统计脚本最新值 |
| `note` | 阻塞原因或适配器引用 |

规则：

- 统计值只减不增。某切片导致文件计数上升时，必须在 `note` 中说明原因，并在同批次内降回。
- 新增文件立即登记；删除文件保留一行并标记 `deleted`。
- 测试文件随被测文件归属同一批次。

### 4.3 适配器账本

`_ref/progress/rust-idiom-migration/adapters.tsv`，列为：
`name`、`location`、`introduced_by`、`consumers`、`retire_in`、`retire_condition`、`status`。

### 4.4 证据与进度记录

- 每个切片的证据放在 `_ref/progress/rust-idiom-migration/evidence/<slice-id>/<run-id>/`：
  精确命令、源码身份、binary hash、退出码、stdout/stderr 摘要、首次失败、清理结果。
- `README.md` 只维护当前批次、已完成切片和证据入口；`exploration.md` 按日期记录行动、失败路径和已证伪假设。
- 一次性运行产物放 `_ref/tmp/<run>/`，Cargo 产物使用默认 `target/`，不设置 `CARGO_TARGET_DIR`。

## 5. 验证策略

### 5.1 验证分层

| 标记 | 内容 | 使用时机 |
|---|---|---|
| V0 | `cargo check --workspace --locked --all-targets`；可见性与适配器账本核对 | 每个切片 |
| V1 | 受影响域的单元/契约测试：`cargo test --locked --lib '<module>::'` | 每个切片 |
| V2 | 统计脚本与台账：计数不升；无新增 foreign 声明、`static mut`、`no_mangle` | 每个切片 |
| V3 | 隔离的 CLI/PTY/control/process e2e（`tests/e2e/*.sh`） | 涉及生命周期、IO、交互的切片；每个批次出口 |
| V4 | 固定上游 regress 的定向 case | 批次指定的切片；每个批次出口 |
| V5 | debug/release 全量：`cargo test --workspace --locked --all-targets`、`just verify --full`、release 快照上游 151 项 | 每个批次出口；R0 基线 |
| V6 | `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` | 已完成域逐步启用；B14 全仓 |

基础命令（执行时核对入口是否仍存在，只能更新路径，不能借此缩小范围）：

```sh
cargo check --workspace --locked --all-targets
cargo test --workspace --locked --all-targets
cargo test --workspace --locked --release --all-targets
just verify --full
bash tests/upstream/run-regress.sh --source "$TMUX_SOURCE" --binary "$SNAPSHOT" --jobs 64 <case>...
bash tests/e2e/cli-smoke.sh --binary "$SNAPSHOT"
bash tests/e2e/run-pty.sh --binary "$SNAPSHOT"
```

- `TMUX_SOURCE` 必须通过 `tests/upstream/tmux-regress.sha256` 校验。
- `SNAPSHOT` 是刚构建产物的只读副本并记录 SHA-256；不连接默认或共享 socket。
- 各批次列出的 case 名是固定上游 `.sh` 的 basename；通配形式先经 runner 清单解析为显式集合，
  匹配数大于零且 completed 等于 selected。

### 5.2 真实运行

涉及输入输出、全屏程序、resize、detach/reattach、多 client、control mode 的切片，
除自动化测试外，负责人在 bwrap 隔离环境中用真实 PTY 操作一次并保存输出证据。

### 5.3 算法变化时的差分测试

默认不改算法。以下情况必须在旧实现删除前补差分测试：

- 容器替换改变了遍历或查找路径（如 grid 行存储、options 作用域链、key 表查找）；
- 解析器或编码器的实现方式变化（`cmd_parse`、`key_string`、`vis/unvis`、`input` 状态机、format 展开）；
- libc 函数被 Rust 实现替换（`strtonum`、`fnmatch`、`getopt`、base64、字符宽度）。

做法：在 `#[cfg(test)]` 中保留旧实现的调用入口，用固定语料加 proptest 生成的输入逐一比较输出、
错误和副作用；通过后删除旧实现，并保留语料为回归测试。

### 5.4 性能

B1–B3（`Cell`、`Grid`、`InputParser`、tty 输出）和 B9 的 pane 数据处于热路径。
这些切片按 [docs/perf.md](../docs/perf.md) 用 `tests/perf/` 做同工作量 A/B 比较，要求不比基线慢；
超过噪声范围的退化须在同批次内解决或回退该切片。不据此宣称性能提升。

> 2026-09-26 用户决定：本次改造暂不做任何性能相关处理（不建性能基线、不跑 A/B）。
> 各批次“验证”中的“热路径 A/B”暂停执行，恢复时间由用户另定；不据此宣称性能无退化。

### 5.5 纪律

- 所有前台命令设显式 timeout 且不超过 240 秒；更长的构建或测试拆成多个前台步骤，
  不使用 `long-job` 后台 worker（见 `AGENTS.md`）。
- 发现 bug 时先取得失败证据再修复，不顺手修改未授权行为。
- 基线已有的失败记录在案并隔离，不用重试掩盖首次失败。
- 负向检查必须因预期原因失败，不能把语法错误、缺工具或超时当作通过。

## 6. 调度规则

- 类型切片串行；两个类型切片的消费方文件集合不相交时可以并行。
- 文件切片可以并行，前提是文件不同且都不在进行中的类型切片消费方集合内。
- 大文件（`ui/window_copy.rs`、`format/mod.rs`、`config/key_string.rs`、`terminal/input.rs`、
  `mux/window.rs`、`terminal/screen_write.rs`、`app/server_client.rs`、`config/options_table.rs`、
  `ui/window_customize.rs`、`terminal/tty.rs`、`terminal/colour.rs`、`command/cmd_parse.rs`、
  `terminal/tty_keys.rs`、`terminal/grid.rs`）的文件切片按函数组拆段，同一时间只允许一个段在修改。
- 委派给子代理时，一个子代理负责一个切片；B12 起切片按"入口家族"纵向划分（定义与全仓调用点归同一切片，家族在片内
  闭合：加新版本 → 改全部调用方 → 删旧版本），工作时限 soft 90 分钟（之后不开新组）、hard 120 分钟（用户 2026-10-01
  放宽）。提示中给出家族清单、调用点分布、手法序列和一项定向验收；跨片前置（访问器、fn 指针类型签名、机械的参数传播）
  由主线程在派发前完成。全量门禁（V5/V6）与运行时对照（冒烟、生命周期、control e2e、上游子集）由主线程在合并时统一执行。
- 批次之间按依赖推进；依赖满足的后续批次可以与当前批次的文件切片重叠。

## 7. 批次计划

每个批次列出目标、依赖、类型切片、文件切片、出口标准和定向验证。
文件切片的范围由附录 A 的归属表确定；这里只列需要特别说明的切片。

### R0 准备（不属于批次编号，所有批次的前置）

- [x] **R0.1 契约同步**：更新 `AGENTS.md` 与 `docs/devguide.md` 中与 v2 冲突的条款：
  “`libc_bindings.rs` 为 canonical 系统边界”改为“过渡边界，B13 删除”；
  增加“结构、命名、内部表示可以演进，约束为用户可见行为、资源安全、来源可追溯”；
  增加终态 unsafe 规则。只改条款，不记录进度。
- [x] **R0.2 行为基线**：对当前 HEAD 运行 V5，冻结 debug/release 快照和 hash，记录全部首次失败及归因。
  （2026-09-26：release 快照的上游 151 项经用户决定不重复，debug 快照已 151/151。）
  证据 `evidence/r0-baseline/<run-id>/`。
- [x] **R0.3 统计与台账**：完成 `_ref/script/c-trace-census.sh`，生成首版 `file-ledger.tsv` 和空的 `adapters.tsv`。
  台账覆盖 `src/` 全部 `.rs`，与附录 A 一致；缺一个文件或多一个文件时脚本报错。
- [x] **R0.4 依赖决策**：按 D1、D2 的结论把选定依赖加入 `Cargo.toml` 并锁版本。
- [x] **R0.5 进度账本重建**：`_ref/progress/rust-idiom-migration/README.md` 改为 v2 格式，
  记录 v1 已完成内容和 §1.2 的现状；`exploration.md` 追加本次计划切换。

出口：基线证据完整；统计和台账可复现；契约与计划一致。

### B0 基础设施

- 目标：提供后续所有批次都要用的 Rust 基础设施，处理纯函数型 compat 模块和数学/编码类 libc 依赖。
- 依赖：R0。

类型切片：

- [x] **B0.T1 日志 API**（owner `app/log.rs`）：新增 `log_debug!` 等宏，底层 `fmt::Arguments`；
  为 `*const c_char`、`&[u8]`、`&CStr` 提供不做 lossy 转换的字节 Display 包装。
  旧变参 `log_debug` 等保留为过渡入口并登记适配器（退休：B12）。本切片不迁移调用点。
- [x] **B0.T2 格式化分配**：为 `xasprintf/xsnprintf` 的调用场景提供返回 `Vec<u8>`/`CString` 的 `write!` 形式 helper；
  旧函数登记适配器（退休：B12）。（既有 `platform/bytes.rs` 的 `ByteWriter` 已满足，未新增代码。）
- [x] **B0.T3 致命错误**：`fatal`/`fatalx` 提供宏形式，保持日志、退出码和 abort 语义；旧变参入口登记适配器。
  （`fatal!(error, ...)` 显式接收 `Errno`，见 §3.1 原则 11。）
- [x] **B0.T4 数学与编码**：`fabs/fmod/round/abs/llabs` 改为 Rust 整数/浮点方法；
  `__b64_pton/__b64_ntop` 改为 Rust 实现（差分测试对照 libresolv）；删除 `build.rs` 中 `m`、`resolv` 链接。
- [x] **B0.T5 字节串转换**：按 `docs/devguide.md` 的字节串约定（D2），在 `platform/` 提供过渡期常用转换
  （`*const c_char`/`&CStr` ↔ `&[u8]`/`&BStr`、NUL 处理），写明哪些转换只能出现在 OS 边界。

文件切片：

- [x] **B0.F1 compat 纯函数**：`vis.rs`、`unvis.rs`、`strtonum.rs`、`recallocarray.rs`、`freezero.rs`、
  `htonll.rs`、`ntohll.rs`、`getprogname.rs` 改为 safe 的字节或整数函数，调用点保持可用；
  `vis/unvis/strtonum` 做差分测试。（`freezero`/`htonll`/`ntohll` 为死代码，已删除；三者核心 safe，
  C 签名适配器与 C-heap 的 `recallocarray` 登记在适配器账本。）
- [x] **B0.F2 getopt**：`getopt_long.rs`（15 个 `static mut`）改为持有状态的 `GetOpt` 结构，
  迭代 `&[OsString]` 或字节参数，保持 BSD getopt 语义；差分测试覆盖选项组合、`--`、缺参、未知选项。
  （迭代 `&[&CStr]`；无调用者的 long-option/permute 机制与 `struct option` 一并删除。）
- [x] **B0.F3 platform 工具**：`cstr_key.rs`、`opaque.rs`、`bytes.rs`、`xmalloc.rs` 的本地清理；
  `xmalloc.rs` 保留到 B13（仍有调用者），但补充退休计划。（退休条件见适配器 `xmalloc-c-heap`。）

出口：日志、格式化、致命错误都有 Rust 入口；不再链接 `libm`、`libresolv`；compat 纯函数无 unsafe。
验证：V0–V2；B0.T4 做 base64 差分；B0.F2 跑 `tests/argv_bytes.rs` 和 CLI smoke；批次出口 V5。

### B1 终端值类型

- 目标：终端相关的值类型成为 Rust 原生类型。它们没有生命周期，被三十多个文件使用，是后续所有 safe 化的叶子。
- 依赖：B0。

类型切片（按顺序）：

- [x] **B1.P 自引用 foreign 声明改 `use`**（2026-09-26 补入）：模块内 `extern "C" {}` 重新声明本 crate
  已定义的函数/静态，会让 `improper_ctypes` 经指针追到值类型，使其无法去掉 `repr(C)`。全仓除
  `libc_bindings.rs`、`environment` 的不透明类型（B4.T5）与 base64 测试参照外全部改为 `use`（foreign_decls 1160→197）。
- [x] **B1.T1 `utf8_data` → `Utf8Char`**（定义于 `terminal/grid.rs`）：M3 封装 `size/width/data` 访问，
  再换成固定容量字节数组加长度和宽度的结构；非法状态不可表示。（实际定义在 `terminal/utf8.rs`；解码进度 `decoded`
  仍在同一值内；无 `repr(C)`；`Default`/`From<u8>`。）
- [x] **B1.T2 颜色 → `enum Colour`**（`terminal/colour.rs`）（2026-09-26：`Colour`/`AnsiColour`/`ThemeColour`，
  tmux 的 -1 为 `Colour::Unset`（B1.T3d，按用户决定；tty 映射为 Default、capture 输出 39/49/59，与 C 逐字节一致）；`ColourPalette` 移入 `colour.rs`；`grid_cell`/`style` 颜色字段因需重写 tty 颜色算法移到 B1.T3b）：`Default`、`Terminal`、`Palette(u8)`、`Rgb(u8,u8,u8)` 等，
  覆盖原整数编码的所有标志位；M3 先封装 `COLOUR_FLAG_*` 判断，再 M4 换表示。
  `colour_palette`（定义于 `mux/window.rs`）一并改为拥有型结构。
- [x] **B1.T3 属性与单元格**（2026-09-26，拆 T3a bitflags / T3b 颜色字段与 tty 颜色选择重写（差分测试）/
  T3c 改名 `Cell` 去 `repr(C)`；T3b 修复了 T2 漏掉的 pane 调色板初始化）：`attr: u_short` → `Attrs` bitflags；`flags: u_char` → `CellFlags` bitflags；
  `grid_cell` → `Cell { ch: Utf8Char, attrs, flags, fg, bg, us: Colour, link }`，M13 改名。
  热路径切片，按 §5.4 做 A/B。
- [x] **B1.T4 样式**（`terminal/style.rs`）（2026-09-26：`Style` + `Align/List/RangeType/DefaultType`，
  `RangeString`，width/pad 用 `Option<u32>`；零内存仍合法由编译期断言锁定）：`style` → `Style`，对齐、列表、范围类型等整数字段改 enum。
- [x] **B1.T5 超链接**（`terminal/hyperlinks.rs`）：注册表改拥有型存储，`link` 字段为 `Option<LinkId>`。
  （全局 `HyperlinkStore` 保留 C 的全进程 LRU；screen 仍 calloc，保留 init/copy/reset/free 与引用计数，M7 待 screen M1。）
- [x] **B1.T6 按键**（拆 T6a `MouseEvent` 移入 `tty_keys.rs` / T6b `Key` + `KeyModifiers`，特殊键为 `Key::*` 关联常量）：`key_code` → `Key` newtype（修饰位用 bitflags）；
  `mouse_event` 从 `app/server_client.rs` 移到终端按键模块并改为 Rust 结构。

文件切片：

- [x] **B1.F1** `terminal/utf8.rs`、`utf8_combined.rs`：`static mut` 表改 `static`；宽度查询仍经 libc wcwidth（D4 于 B13 处理）。
- [x] **B1.F2** `terminal/colour.rs`：名称表改 `static` 数组；解析/格式化函数改 `&[u8] -> Result`。（`parse_x11` 去 `sscanf`）
- [x] **B1.F3** `terminal/attributes.rs`、`style.rs`、`hyperlinks.rs` 的本地清理。
- [x] **B1.F4** `config/key_string.rs`：键名表改 `static` 数组；解析与打印改 safe 函数，差分测试覆盖全部键名往返。

B1 于 2026-09-26 出口：V5 `verify --full` PASS（上游 151/151），证据 `_ref/progress/rust-idiom-migration/evidence/b1-exit/20260926/`；
热路径 A/B 按用户决定暂停。

出口：上述类型在全仓只有一份 Rust 定义；这些文件第一遍完成；`grid.rs` 中值类型部分无 `repr(C)`。
验证：V0–V2；上游 `utf8-test combine-test capture-pane-sgr0 capture-pane-hyperlink style-trim tab-cell-background`；
热路径 A/B；批次出口 V5。

### B2 终端存储

- 目标：grid、line、screen 及写入上下文成为 Rust 拥有型结构。
- 依赖：B1。

类型切片：

- [x] **B2.T1 `grid_line` → `Line`**：单元格存储改 `Vec<Cell>`，扩展单元格改拥有型容器；M1 + M2 + M7。
  （与 T2 合并执行：行存于 C 数组时不能带 Drop 字段。每格保留 5 字节 `PackedCell` 以免历史内存成倍增长；
  `ExtendedCell` 存 `Colour`/`Option<LinkId>`；19 步场景快照 SHA 改前改后一致。）
- [x] **B2.T2 `grid` → `Grid`**（`Vec<Line>`：未转换消费方跨调用持有 `*mut Line`；类型名与标量字段 M13 改名待后续）：行存储改 `VecDeque<Line>` 或 `Vec<Line>`（以 reflow 与历史裁剪的访问模式选型）；
  M3 封装行访问后换表示；`grid_free` 改 Drop。差分测试覆盖 resize/reflow/历史裁剪/清除。
- [x] **B2.T3 `screen_sel`、选择区域**：改 Rust 结构与 enum 模式。（内联 `Option<Selection>` + `ModeKeys`）
- [x] **B2.T4 `screen` → `Screen`**：M1 翻转分配；`grid`、备用屏、标题、tab 位、光标样式等字段改拥有型；M7。
  （去 `Copy`/`repr(C)`；`screen_init` 用 `ptr::write`，`screen_free` 回写 default；主 grid 仍为 `*mut`（约 580 处跨调用持有）；
  `Hyperlinks` 为 RAII 句柄。拆出 **B2.T4b**：`mode` 改 `ScreenMode` bitflags 并合并 `MODE_*`（与 `tty.mode` 共用位）；M13 改名随后。）
- [x] **B2.T4b `ScreenMode`**（`ALL_MODES` 保留 tmux 的 0xffffff，清位只用 `remove`/`difference`）：`screen.mode`/`default_mode`（及共用位的 `tty.mode` 读取点）改 bitflags，删除各文件重复的 `MODE_*`。
- [x] **B2.T5 `screen_write_ctx` → `ScreenWriter<'a>`**（2026-09-26：未带 `'a`——input_ctx、prompt、draw.rs 数组与
  window_copy 双 writer 跨调用持有指针；`finish()` 显式收尾，刷新时机逐处保持；收集队列为 `Vec<WriteLine>`，快照 hash 不变）：`screen_write_citem` 队列改拥有型容器；
  `start/stop` 配对改为构造与 Drop 或显式 `finish`，保持刷新时机。

文件切片：

- [x] **B2.F1** `terminal/grid.rs`（拆两段：存储与 reflow）。（C 名 `grid_*` 为薄包装）
- [x] **B2.F2** `terminal/grid_reader.rs`、`grid_view.rs`。（`GridReader<'a>`，400 个随机 grid 差分）
- [x] **B2.F3** `terminal/screen.rs`。（mode 字符串 `Display`；`screen_print` 返回 `Vec<u8>`，经差分）
- [x] **B2.F4** `terminal/screen_write.rs`（5.5k 行，按“单元格写入 / 行操作 / 滚动与清除 / 批量刷新”拆段）。（5404→3732 行）
- [x] **B2.R 改名收尾**（2026-09-26 补入；`Grid`/`Screen`/`GridFlags`/`LineFlags`/`Osc133Marks`，上游 32/32）：M13 `grid`→`Grid`、`screen`→`Screen` 及标量字段
  （`sx/sy/hsize/hscrolled/hlimit`、`cx/cy/rupper/rlower/saved_*`）改可读名；`Line.flags` 改 `LineFlags`、`osc133_data` 改名；
  `screen_alternate_on/off` 标志改 `bool`。各文件切片为避免并发冲突推迟到此。

出口：grid/screen 族无裸指针字段、无 `*_free`；这些文件第一遍完成。
验证：V0–V2；上游 `capture-pane-*`、`screen-redraw-*` 中涉及 grid 的 case、`cursor-test*`；真实 PTY 全屏程序与 resize；
热路径 A/B；批次出口 V5。

> 2026-09-26 检查点：类型与文件切片完成，V5 `verify --full` PASS（上游 151/151），证据
> `_ref/progress/rust-idiom-migration/evidence/b2-b4-exit/20260926/`。出口条件**未全部满足**：`screen.grid` 仍为 `*mut grid`
> （约 580 处跨调用持有 grid 指针）、`screen_free`/`grid_create`/`grid_destroy` 仍为 C 名薄包装（Screen 仍嵌于 calloc 的 owner），
> 这些依赖 owner（window_pane、各 mode data）转为拥有型，归 B9/B12；B2.R 改名收尾待做。

### B3 终端输入与 tty

- 目标：输入解析器、tty 输出、终端能力与按键解码成为显式状态的 Rust 结构。
- 依赖：B2。

类型切片：

- [x] **B3.T1 `input_ctx` → `InputParser`**（`enum InputState` + static 转移表；快照 ~50 语料 × 6 种分块 hash 不变；
  esc/csi 查表、handler 去 `extern "C"` 留 B3.F1）：状态表改 enum 状态机，参数、中间字符、字符串缓冲改有上界的拥有型容器；
  跨读取的 UTF-8/escape 状态显式保存；差分测试覆盖逐字节与任意分块。
- [x] **B3.T2 `tty_term` → `TermCaps`**（`TermCapValue` 定长表、`TermFlags`、`static TERM_FEATURES`；快照 hash 不变；
  `tty.term` 裸指针适配器 `term-caps-raw-owner`、登记表 `TERMS` 留 B10）：能力快照改 typed 结构；`tty_features.rs` 的 46 个 `static mut` 改 `static` 表。
- [x] **B3.T3 `tty_key` 树 → 按键 trie/map**（`KeyTrie`，子节点保插入序以保留调试日志；快照 9035 行不变；
  空 `user-keys` 序列在 C 为越界读 UB，现忽略——待用户确认后登记 DIFF.md）：保持最长匹配和超时语义；差分测试覆盖全部内置序列。
- [x] **B3.T4 `tty` 内部状态**（`TtyFlags`、`window_bigger: bool`、`cursor_colour: Colour`、字段可读名；
  `visible_ranges` 为 mux 共享类型，归 B7/B9）：输出缓冲、光标/属性缓存、模式标志改 Rust 结构与 bitflags；
  与 `client` 的关系在 B10 处理，本切片只转换 tty 自有字段。

文件切片：

- [x] **B3.F1**（`extern "C" fn` 70→0、`wrapping_` 60→9、7 个差分测试 + 恶意参数测试；`input_request` 结构归 B9/B10）`terminal/input.rs`（6.5k 行，按“状态机 / CSI / OSC 与 DCS / 回复与请求”拆段）及 `terminal/input/*_tests.rs`。
- [x] **B3.F2** `terminal/input_keys.rs`。（按键/鼠标编码快照 45.9 万/22.1 万行不变；`INPUT_KEYS` 为 `LazyLock` 只读表）
- [x] **B3.F3**（`tty_ctx` → 可读字段 + `TtyContextFlags` + `TtyCommandArgument`；`extern "C" fn` 106→2、`wrapping_` 179→83，
  剩余均注释；clamp 差分 >10k 组；out-param 签名 `tty_window_offset` 等归后续）`terminal/tty.rs`（4.7k 行，按“输出队列 / 属性与颜色 / 绘制命令 / 模式与光标”拆段）。
- [x] **B3.F4** `terminal/tty_keys.rs`、`tty_term.rs`、`tty_features.rs`、`tty_acs.rs`、`tty_draw.rs`、`tty_driver.rs`。
  （回复解析器 `Unparsed`/`Parsed<T>`，9 组差分；tty_term 三个 C 缓冲改返回 `Vec`；`TERMS` 留 B10）
- [x] **B3.F5**（tparm `expand` 返回 `Option<Vec<u8>>`；`snprintf` 留 B13）`terminal/terminfo/*` 核查：确认无剩余 C 形态，第二遍记 `n/a`。

出口：terminal 域除依赖 `client` 的签名外，第一遍全部完成；解析器畸形/截断输入不 panic、缓冲有界。
（2026-09-26 出口：B3 全部勾选；V5 第 1 次 150/151（`osc-11colours` 分组首项 `sleep 0.25` 在负载下读到 `default`，
单跑 3/3 PASS），第 2 次 V5 全 PASS；证据 `evidence/b3-b5-exit/20260926/`。遗留：`screen_write`/`grid_view` 的
`// Wraps like C:` 哨兵语义需结构性切片；`tty_window_offset` 等 out-param 与 `input_request` 结构归 B9/B10/B12。）
验证：V0–V3；上游 `input-*.sh`、`tty-keys`、`client-key-order-focus`、`tty-draw-line`、`am-terminal`、`decrqm-sync`、
`sync-output-atomic`、`sync-output-cursor`；`tests/e2e/terminfo.sh`；热路径 A/B；批次出口 V5。

### B4 配置与环境

- 目标：选项 schema、选项存储、按键绑定、配置加载和环境变量成为 Rust 原生结构。
- 依赖：B1（可与 B2、B3 并行）。

类型切片：

- [x] **B4.T1 选项 schema**（`static OPTIONS_TABLE: [OptionDef]`，`OptionKind`/`OptionScope`/`OptionFlags`；
  min/max/choices 仍为独立字段）：`options_table_entry` 改 `OptionDef`，`options_table.rs`（30 个 `static mut`、大量 `C2Rust_Unnamed`）
  改为 `static` 表；选项类型、作用域、取值范围用 enum。
- [x] **B4.T2 `options_value` → `enum OptionValue`**：M3 + M4；array 值从全局索引移入 value 自身（`BTreeMap<u32, BString>`）。
  （实为 `BTreeMap<ArrayKey, ..>`，`ArrayKey { Index(u32), Name }`：固定基线的数组也接受命名 key。）
- [x] **B4.T3 `options`/`options_entry` → `OptionStore`**：M1 + M2 + M7；父作用域保持指针语义直到 B9，
  届时改为作用域枚举加 ID。（与 T2 合并；旧 C 类型名暂为 `pub type` 别名，适配器 `options-type-aliases`。）
- [x] **B4.T4 按键绑定**：`key_table`/`key_binding` 改拥有型结构，命令列表字段在 B5.T2 后改为 `CmdList`。
  （全局表 `BTreeMap<CString, NonNull<KeyTable>>` 持一份计数引用；`list-keys` 四种输出与固定 C 逐字节一致。）
- [x] **B4.T5 环境**（`Environment` + `EnvironmentValue { Cleared, Value }` + `hidden: bool`；指针包装为适配器）：`environ` 存储改拥有型有序字节 map，显式区分 Missing/Cleared/Value 与 hidden 标志；
  删除 `environment/mod.rs` 的 foreign 声明。

文件切片：

- [x] **B4.F1** `config/options.rs`（拆两段：存储与 array）及测试。（`OptionError`/Result 化；C 形态接口与类型别名由
  "B4.F1 收尾"切片退休）
- [x] **B4.F2** `config/options_table.rs`（按表段拆分，纯机械）。
- [x] **B4.F3** `config/key_bindings.rs`、`cfg.rs` 及测试；`cfg.rs` 的文件读取改 `std::fs`/`BufRead`，保持错误文本。
  （`FileInput` 复刻 glibc getc/ungetc，经差分；与固定 C 对照 14 场景 42 项输出一致；`repeat: bool`）
- [x] **B4.F4** `environment/mod.rs` 及测试。（删除死代码 `environ_push`）

出口：config 与 environment 域无 union、无 `static mut`、无 `C2Rust_Unnamed`；第一遍完成。
（2026-09-26 出口：无 union、无 `C2Rust_Unnamed`、第一遍完成，V5 PASS；余 9 个 `static mut` 为进程级全局
（`cfg.rs` 7、`key_bindings.rs` 2），按 M8 由 B10 移入角色状态，本批不另立状态结构。）
验证：V0–V2；上游 `options-array options-scope options-values show-options-output conf-syntax environ environ-update
new-session-environment`；非 UTF-8 环境值与 hidden/cleared 用例；批次出口 V5。

### B5 命令核心

- 目标：参数、命令、命令列表、解析器、队列和目标解析成为 Rust 原生结构，命令执行签名 safe 化的第一步。
- 依赖：B4。

类型切片：

- [x] **B5.T1 `args_value` → `enum ArgValue`，`args` → `Args`**（快照 618 行 hash 不变；`pub type args` 别名待 B5 改名切片退休）：M3 + M4 + M1 + M7；
  flag 集合用 bitset 或有序 map，保持重复 flag、取值顺序与打印格式。
- [x] **B5.T2 `cmd`/`cmd_list` → `Command`/`CmdList`**（`Rc<CmdList>`：绑定与其 `{ }` 参数共享、队列 item 持有期间可被重绑，
  测试 `rebound_key_commands_run_while_queued`；快照 hash 不变）：拥有型；引用计数改为所有权或 `Rc`（仅当共享确实存在且有测试证明）。
- [x] **B5.T3 命令执行签名**（`CmdFlow`/`CmdError`/`CmdResult`，`static CMD_TABLE: [&cmd_entry; 92]`，`CmdEntryFlags`；
  `legacy_exec!` 适配器退休于 B6；上游 151/151）：`cmd_retval` → `enum CmdFlow { Normal, Wait, Stop }`，错误改 `CmdError`；
  `cmd_entry.exec` 改为 safe `fn` 指针类型；93 项注册表改为 `static` 表。
  本切片只改签名形态和注册表，handler 函数体由适配包装保持可编译（登记适配器，退休：B6）。
- [x] **B5.T4 解析器语义值**（`ParseValue`/`ParseCommand`/`ParseArgument`/`ParseContext`，LALR 表改 `static`；快照 hash 不变；
  入口的 `static mut pr: cmd_parse_result` 改 `Result` 需 13 个消费方，归 B5.F3）：`YYSTYPE`/`yyalloc` union 改 enum；`cmd_parse_command`/`cmd_parse_argument` 改拥有型 AST；
  全局 parse state 改 `ParseContext` 结构。表驱动算法保留（D3）。
- [x] **B5.T5 队列**（`QueueItem`/`QueueItemKind`/`ItemLifecycle`/`CommandQueue`/`QueueState`（`Rc`），回调返回 `CmdResult`；
  适配器 `cmdq-raw-handles`；`QueueState.flags` 已由 B5.T6 改 `QueueStateFlags`；上游 151/151）：`cmdq_item`/`cmdq_list` M1 + M2；item 状态改 enum；等待/续执行/取消显式建模；
  对 client/session 的引用保留到 B9/B10。
- [x] **B5.T6 目标解析**（`TargetKind`、`FindFlags`（含 `cmd_find_state.flags` 与 `cmd_find_from_*`）、`QueueStateFlags`；
  `idx` 的 -1 哨兵仍 `c_int`）：`cmd_find_state` 保留对象指针字段到 B9，本切片只转换其标志与本地状态。

文件切片：

- [x] **B5.F1** `command/arguments.rs` 及测试。（`args_parse` → `Result<Box<Args>, ArgsError>`；ctype 经 5 locale 差分）
- [x] **B5.F2** `command/cmd.rs`。（模板替换/转义/argv 打包改切片实现，差分通过；`args_*` 指针包装留 B6/B12）
- [x] **B5.F3**（入口返回 `Result<Rc<CmdList>, ParseError>`；ctype/sscanf 经 5 种 locale 差分后改 Rust；`wctomb`/`getpw*` 留 B13）`command/cmd_parse.rs`（3.7k 行，按“词法 / 语义动作 / 条件与嵌套 / 输出”拆段）；差分测试覆盖引号、转义、条件、
  环境赋值、嵌套 source、非 UTF-8 参数。
- [x] **B5.F4** `command/cmd_queue.rs`、`cmd_find.rs`。（`TargetSpec::parse`，差分 18 万+；`cmd_find_state: Default`；
  `idx` -1 哨兵 40+ 消费方留 B12）

出口：命令核心第一遍完成；注册表为 safe `static` 表；B5.T3 的适配器仍存在但已登记。
（2026-09-26 出口：B5 全部勾选，满足；V5 同 B3 出口记录。）
验证：V0–V2；上游 `list-commands command-alias cmd-template-replace conf-syntax command-order if-shell-nested
targets targets-panes wait-for-E`；argv bytes；批次出口 V5。

### B6 命令 handler 第一遍

- 目标：61 个 handler 文件完成本地清理，退休 B5.T3 的执行适配器。
- 依赖：B5。按族并行，每族可再拆成多个文件切片。

- [x] **B6.F1 session/client 族**（12）：`attach_session detach_client kill_session kill_server new_session rename_session
  switch_client lock_server list_sessions list_clients server_access refresh_client`。
- [x] **B6.F2 window/pane 族**（23）：`break_pane join_pane kill_pane kill_window move_window new_window rename_window
  resize_pane resize_window respawn_pane respawn_window rotate_window select_layout select_pane select_window split_window
  swap_pane swap_window find_window list_panes list_windows capture_pane pipe_pane`。
- [x] **B6.F3 配置/按键/环境族**（10）：`bind_key unbind_key list_keys list_commands set_option show_options
  set_environment show_environment source_file send_keys`。
- [x] **B6.F4 buffer 族**（5）：`list_buffers load_buffer paste_buffer save_buffer set_buffer`。
- [x] **B6.F5 交互族**（8）：`choose_tree command_prompt confirm_before copy_mode display_menu display_message
  show_messages show_prompt_history`。
- [x] **B6.F6 流程控制族**（3）：`if_shell run_shell wait_for`。

每个 handler：`exec` 直接返回 `Result<CmdFlow, CmdError>`；局部 C 字符串、`static mut`、出参、循环改为 Rust 形式；
日志与格式化改用 B0 宏；foreign 声明改 `use`。对象指针参数保留到 B12。

出口：B5.T3 适配器删除；61 个文件第一遍完成。
验证：每族运行其命令相关的上游 case；批次出口 V5。
（2026-09-27 出口：`CmdExec` 为 `unsafe fn(&Command, *mut cmdq_item, &mut IoContext) -> CmdResult`，61 个 handler
直接注册；`legacy_exec!`、`cmd_retval` 删除；V5 151/151、nextest 956/956、terminal-diff 400/400、排序对照 92/92。）

### B7 UI 与模式框架

- 目标：窗口模式、mode tree、菜单、弹窗、提示、状态栏成为 trait 与拥有型结构。
- 依赖：B2、B5。

类型切片：

- [x] **B7.T1 `window_mode` → `trait WindowMode`**（定义于 `mux/window.rs`）：M5 第 1–3 步，
  新增 `LegacyMode` 适配器（退休：B7 出口）；`window_mode_entry` 改为持有 `Box<dyn WindowMode>` 的结构。
- [x] **B7.T2 `mode_tree_data` → `ModeTree<T: TreeItem>`**（实为 `dyn TreeMode` + `enum TreeItem`，避免泛型扩散）：`void *` 回调改 trait 方法；与 tree 族模式同步迁移。
- [x] **B7.T3 覆盖层**：menu、popup、prompt 的数据结构改拥有型，回调改闭包或 trait。

文件切片（每个模式迁移时完成 M5 第 4 步，即去掉 `LegacyMode`）：

- [x] **B7.F1** `ui/window_clock.rs`（首个试点）。
- [x] **B7.F2** `ui/window_buffer.rs`、`window_client.rs`、`window_switch.rs`。
- [x] **B7.F3** `ui/mode_tree.rs`、`window_tree.rs`、`window_panes.rs`。
- [x] **B7.F4** `ui/window_customize.rs`（4.9k 行，拆段）。
- [x] **B7.F5** `ui/window_copy.rs`（10.3k 行，含 copy 与 view 两个模式；按“移动 / 选择 / 搜索 / 命令表 / 绘制”拆段）。
- [x] **B7.F6** `ui/menu.rs`、`popup.rs`、`prompt.rs`、`prompt_history.rs`、`status.rs`、`screen_redraw.rs`、
  `window_border.rs`、`sort.rs`（21 个 `static mut`）及测试。

出口：12 个模式实现均直接实现 trait，`LegacyMode` 删除；ui 域第一遍完成。
（2026-09-27 出口：实际 9 个 mode 描述符（copy/view 共用数据）均直接实现 `WindowMode`；嵌套分发共享同一状态、
`free` 在 C 的时点执行、内存在最外层分发返回后释放；`LegacyMode`、旧回调表、`entry.data` 删除。V5 151/151、
nextest 958/958、terminal-diff 400/400、排序对照 92/92；各模式真实 PTY 与固定基线 capture-pane 逐字一致。
ui 中其他模块调用的 `pub extern "C"` 函数与 `no_mangle` 归 B12；`prompt_history` 的单个全局 owner 归 B10。）
验证：V0–V3；上游 `copy-mode-*.sh screen-redraw-*.sh prompt-*.sh choose-tree choose-client choose-buffer clock-mode
customize-mode menu-mouse display-panes mode-kill mode-mutation`；负责人真实 PTY 操作各模式；批次出口 V5。

### B8 format

- 目标：format 求值上下文、条目、缓存与 job 接口成为 Rust 原生结构。
- 依赖：B4、B5（可与 B7 并行）。

类型切片：

- [x] **B8.T1 `format_tree` → `FormatContext`**：条目表改拥有型 map，对象引用暂保留指针到 B9。（此前各轮已完成：有序 `Vec<FormatEntry>`）
- [x] **B8.T2 format 条目与回调**：`format_entry` 的回调函数指针改 enum 或 `fn` 表；值改 `BString`。（Rust `fn` 类型；值为 `CString`，边界字节）
- [x] **B8.T3 job 缓存**：format job 状态与缓存改拥有型，失效规则不变。（`FormatJobState`，此前已完成）

文件切片：

- [x] **B8.F1** `format/mod.rs`（9.5k 行，按“变量表 / 修饰符 / 条件与比较 / 展开主循环 / job”拆段）；差分测试覆盖展开语义。
- [x] **B8.F2** `format/draw.rs`。
- [x] **B8.F3** `format/regsub.rs`、`json.rs`、`fuzzy.rs` 及全部 format 测试文件。

（2026-09-27 出口：新增 format 差分工具 `_ref/script/format-diff/`（2,479 例，变异检查检出 112 处），每段后全匹配；
mod.rs 12,053→11,429 行，`extern "C"` 59→0、`no_mangle` 13→0、`static mut` 5→0，`format_modifier` 参数为 `Vec<CString>`；
V5 151/151、nextest 959/959、terminal-diff 400/400。`#()` job 完成后的缓存输出未被差分覆盖。）

出口：format 域第一遍完成。
验证：V0–V2；上游全部 `format-*.sh` 与 `json`；畸形、深度边界、非 UTF-8 输入；批次出口 V5。

### B9 mux 对象图（核心难点）

- 目标：session/window/winlink/pane/layout 成为 registry 拥有的 Rust 结构，跨对象引用全部为 ID。
- 依赖：B2–B8。

前置：

- [x] **B9.P1 生命周期契约测试**（`tests/e2e/lifecycle-contracts.sh`，当前实现与固定 C 基线一致，接入 `just verify`）：在修改表示前补齐状态转换测试——两个 session 链接同一 window 后 detach/unlink；
  pending callback、job、hook 期间销毁 pane/window/session/client；session group；kill-session 的进程退出；
  公开 `$`/`@`/`%` 编号（含 0）与内部 key 分离。测试在当前实现上通过后才进入类型切片。
- [x] **B9.P2 表示决策记录**（`_ref/progress/rust-idiom-migration/b9-representation.md`；出口标准修订待用户确认）：基于 `ModelRegistry` 确定 registry 结构、ID 与代际、删除延迟策略
  （复用 `app/core.rs` 的 `DeferredFree`），写入进度记录；不引入 `Rc<RefCell>` 网状结构。

类型切片（按顺序）：

- [x] **B9.T1 `layout_cell` → `LayoutTree`**（每 window 一个 generational arena，`LayoutCell { tree, key }` 句柄；`layout_cell`/TAILQ/布局裸指针字段删除；叶节点 pane 仍为指针，随 T2 改 key）：节点存储改 arena 加 `LayoutNodeId`，父子指针改 ID；差分测试覆盖布局字符串往返与 resize。
- [x] **B9.T2 `window_pane` → `Pane`**（`PaneFlags`；argv/shell/cwd/tty/searchstr 拥有型；`fd`/`pipe_fd` 删除改借 endpoint；`ictx` Box、`sync_dirty` Vec、mode 栈 Vec、prompt Box；`window` 回指改 `WindowKey`，window 存储保留到最后一个延迟释放的 pane；`dead_time` 秒值。过渡项：`screen` 指针（mode 回调期间与栈顶不同步）、`Screen`/`visible_ranges`/`style_line_entry` 为多 owner 共享类型仍手工释放，`options` 父指针归 T6，TAILQ 链接归 T4）：M1；逐族 M2：进程字段（`argv/shell/cwd/pid/tty`）→ 拥有型；
  `fd` 与 endpoint 统一为一个所有权；屏幕、输入解析器、模式栈、pipe 改拥有型字段；`flags` → bitflags；
  时间字段 → `Instant`/`SystemTime`；M6：`window` 回指改 `WindowId`；M7。
- [x] **B9.T3 `winlink` → `WinLink`**（按决策 5 实施：registry 持有 `Box<winlink>` + `WinLinkKey`，session 索引 `BTreeMap<i32, WinLinkKey>`、current/history/window 反向链接存 key，全局 winlink 表删除；最后一个 link 移出索引后 `session_destroy` 仍读旧 current，Box 最终回收延至 `DeferredFree`）：改为 session 内按索引有序的 `BTreeMap<WinIndex, WindowId>` 条目；删除全局 winlink 指针。
- [x] **B9.T4 `window` → `Window`**（按决策 4：`panes`/`last_panes`/`z_order` 三个 `Vec<PaneKey>`，active/modal/modal_last/was_zoomed 为 `Option<PaneKey>`，pane 的三组 TAILQ 链接删除；`references` 已是 `WindowUsage { links, pins }`）：pane 列表改 `Vec<PaneId>`；`references` 引用计数改为由链接关系计算；M6、M7。
- [x] **B9.T5 `session`/`session_group` → `Session`/`SessionGroup`**（按决策 6：registry 持有 `SessionGroup { name, sessions: Vec<SessionKey> }` + 名字索引，`SESSION_GROUPS` 与 `gentry` 删除；name/cwd `CString`、tio/environ 拥有型、`SessionFlags`、时间保留秒+微秒（活动排序可见）、`references` 只经 add/remove_ref；options 归 T6）：winlink、last 栈、环境、选项改拥有型或 ID；M7。
- [x] **B9.T6 选项作用域与目标状态**（`OptionStore.parent: Option<OptionParent { GlobalSession, GlobalWindow, PaneWindow { model, pane } }>`，pane 的父由其当前 window 推出，`options_set_parent` 删除；`cmd_find_state` 私有 `Option<*Key>` + `CoreHandle`，方法 `session()/winlink()/window()/pane()`，`idx`→`index`。过渡项：选项树仍为 `*mut OptionStore`（window 选项树释放早于保留的 pane 存储），`current` 与可空只读目标仍为裸指针；format_tree/monitor 的对象字段归回收段）：B4.T3 的父作用域指针改为作用域枚举加 ID；`cmd_find_state` 的对象指针改 ID。

T1–T5 已改代码的 unsafe 与命名回收（用户要求一边重构一边解决，不留给文件切片）：把 T1–T5 新增的前缀式
访问函数（`layout_cell_*`、`pane_window`、`window_active` 等、`winlink_window`、`session_current`）改为方法，
能在拥有型数据上完成的逻辑改为 safe `fn`（layout 几何算法改在 `&mut LayoutTree` + key 上运行），参数与局部变量
按原则 13 改完整领域词；调用方持引用（`window.sx` 而不是 `(*(*target).window()).sx`，裸指针在来源处转换一次）；
所触及行的 `::core::ptr::null_mut::<T>()` 等全路径改为 `use std::ptr;` 加 `ptr::null_mut()`；B9 结束时全仓 `unsafe`
须低于 B8 出口的 3,820。现状（grep）：`::core::ptr/mem/ffi::` 全路径约 10k 处、`(*(*` 多重解引用 938 行，
未触及的生成代码随各域文件切片按同一规则清理，不单开全仓机械批次。

文件切片：

- [x] **B9.F1** `mux/window.rs`（5.8k 行，按“window / pane / 模式栈接线 / palette 与样式缓存”拆段）。（五段并行，no_mangle 清零）
- [x] **B9.F2** `mux/session.rs`、`mux/model.rs`、`mux/mod.rs` 及测试。
- [x] **B9.F3** `mux/layout.rs`、`layout_custom.rs`、`layout_set.rs`、`resize.rs` 及测试。
- [x] **B9.F4** `mux/names.rs`、`alerts.rs`、`window_visible.rs`、`spawn.rs`。

出口：mux 域无裸指针字段、无引用计数整数、无 `*_free`；B9.P1 测试全部通过；链接 window 的生命周期正确。
（用户 2026-09-27 决定出口标准保持原要求，不修订。当时余项：裸指针字段 28 个——选项树 `session/window/
window_pane.options`、`window_pane.screen` 与 `window_mode_entry.screen`、`window.name/old_layout`、
`window.pending_lifecycle/latest`（`c_void`）、`window.menu`、`window_pane_prompt.c`、`window_pane.editor`、
cmdq item 指针（`window_pane.wait_item`、`window_pane_input_data.item`、`spawn_context.item`、
`OwnedRespawnRequest.item`）、`spawn_context.client/argv/environ`、`OwnedRespawnArgv.argv`、`spawn_editor_state.path/arg`、
`PaneCloseSet` 端点、`PaneLifecycleCompletion.pane`、`LayoutParseContext.tree/cause`、`visible_ranges.ranges`；
引用计数整数 `session.references`、`window_pane.references`；`*_free`：`window_pane_free`、
`window_pane_request_final_free`、`spawn_editor_free`、`layout_free`。收尾波 B9.X 在 BS C2 门禁后执行。）

- [x] **B9.X 出口收尾**：按字段族并行（共享文件按 hunk 分工）：选项树改拥有型；screen 指针改由 mode 栈推出；
  window 名称/旧布局与 spawn 的 argv/environ/path 改拥有型；lifecycle `c_void` 与 menu 改类型化所有权；client 与
  cmdq item 引用改 key/句柄；layout 解析上下文改借用、visible ranges 改 `Vec`；session/pane 引用计数改 registry
  保活计数（同 window 的 pins）；`*_free` 改 Drop 或所有者方法。
  （2026-09-28：7 个并行切片。选项树 `Box<OptionStore>`（条目按地址回指 store，需稳定地址），window 树随延迟保留的
  window 存储 drop；`pane.screen()` 由首个已初始化 mode 推出，`WindowMode::mode_screen`；`QueueItemId` + 按 id 查找
  队列 `current`；`spawn_context` 拥有 `Vec<BString>`/`Environment`，item/client 改参数，editor 回调为闭包、
  `Drop` 删除临时文件；`LayoutParseContext<'a>` + `Result<_, BString>`、visible ranges `Vec`、`window::clear_layout`；
  session/pane 为 registry pins，pane 零 pin 走 `DeferredFree::Pane`，close set 存 `EndpointHandle`。）

（2026-09-28 B9 出口：mux 域 `raw_ptr_fields` 0、引用计数整数 0、`*_free` 0；全仓 unsafe 3,020（< B8 出口 3,820）。
门禁：typecheck 0 warning（含 probe）、fmt-check、`verify --full` 151/151（含全量单测、lifecycle 契约、PTY 32 项）、
terminal-diff 400/400、format-diff 2479/2479、排序 92/92、layout PASS、ledger 0。热路径 A/B 按用户决定暂停。）
验证：V0–V3；上游 `session-ops window-ops pane-ops session-group-resize layout-custom layout-set layout-nesting-limit
floating-pane-geometry lifecycle-deferred kill-session-process-exit`；多 client 与 linked-window 真实 PTY 操作；
resource probe；热路径 A/B；批次出口 V5。

### BS 字节串收口（D2 落地）

- 目标：按 D2 统一字节串表示。拥有型 `BString`（纯缓冲 `Vec<u8>`），借用 `&BStr`/`&[u8]`，操作用 `bstr` 的
  `ByteSlice`/`ByteVec`；`CString`/`CStr` 只在 OS 调用或尚未转换的 `*const c_char` 调用处当场构造，不作字段存储；
  `String`/`&str` 只用于构造即 UTF-8 的数据，有损转换只用于日志。
- 背景：B8.T2、B9.T5 为配合仍接收 `*const c_char` 的消费方把值存为 `CString`，D2 一直没有专门批次落地。
  2026-09-27 统计：`CString` 685 处（结构体字段 52 个）、`CStr::from_ptr` 316、`.to_bytes()` 423、C 字符串函数
  调用 829、`bstr` 7 处。用户决定（2026-09-27）：B9 的 unsafe 清理轮完成后执行。
- 依赖：B9 unsafe 清理轮。

类型切片（按枢纽 API 而不是按文件推进，每片同时改接口与全部调用方）：

- [x] **BS.T1 统计**：`c-trace-census.sh` 增加 C 字符串函数、`CStr::from_ptr`、`CString` 字段、有损转换四列并纳入 RATCHET。
  （生产代码起点：`c_str_fns` 642、`cstr_from_ptr` 286、`cstring_fields` 43、`lossy` 3）

执行方式：旧接口借出指向内部存储的 `*const c_char`，存储必须等借用消失后才能换成 `BString`。因此每个枢纽分三阶段：
A 在枢纽文件内新增方法式字节接口（旧自由函数保留，全树可编译，文件互不相交可并发）并写接口契约
`_ref/tmp/bs-api/<hub>.md`；B 按目录把调用方切到新方法；C 删除旧函数、存储换 `BString`。
- [x] **BS.T2 format**：条目 key/value、添加与展开的输入输出、modifier 参数改 `BString`/`&BStr`。
  （条目存储 `BString`；`StringCallback` 仍返回 `Option<CString>`，因 `ui/window_copy.rs` 有 4 个实现，写入缓存时一次转换）
- [x] **BS.T3 options 与 environ**：字符串值读写、选项名、环境变量。
- [x] **BS.T4 命令参数与输出**：args 取值、cmdq error/print、目标串、key 名与 key bindings。
  （2026-09-28：T2–T4 经 A/B/C1/C2 四阶段完成，旧 C 形态接口与 `_bytes` 临时名删除；门禁 typecheck 0 warning（含
  probe）、test 1008/1008、`verify --full` 151/151、terminal-diff 400/400、format-diff 2479/2479、排序 92/92、layout PASS、
  ledger 0。余下的 `CString` 字段归 T5。）
- [x] **BS.T5 其余字段**：session name/cwd、pane argv/shell/cwd/tty/searchstr、hyperlinks、tty_term name、job 与
  pipe 命令、menu/status 等剩余 `CString` 字段；exec argv/envp 保持 `Vec<CString>`（exec 边界）。
  （2026-09-28：4 个字段族并行完成，另含 group 名索引、`QueueItem.name`、`TargetSpec`、`args_command_state`、
  `MessageEntry.text`；exec 的 argv/shell/cwd `CString` 在 fork 前于父进程构造。）

（2026-09-28 BS 出口：`CString` 字段只剩 exec 边界 `process/exec.rs` 的 `candidates` 与 status 测试夹具（持有 B10
才转换的 `client.name` C 字段）；四列 `c_str_fns` 642→403、`cstr_from_ptr` 286→143、`cstring_fields` 43→1、`lossy` 3
（均为测试 harness 与 ASCII 能力名，非用户字节）。门禁：typecheck 0 warning（含 probe）、`verify --full` 第 1 次
150/151（`osc-11colours` 负载下读到 `default`，同 B3 记录，单跑 3/3 PASS）、第 2 次 151/151、terminal-diff 400/400、
format-diff 2479/2479、排序 92/92、layout PASS、ledger 0。）

各片同步把触及的 str* 调用改为 `ByteSlice`，删除对应的 `CStr::from_ptr(..).to_bytes()` 与 `.as_ptr()` 往返。

出口：除 exec/OS 边界外无 `CString` 字段；新增四列只降不升；终端与用户字节无有损转换（日志除外）。
验证：来自 IPC、参数、配置的字节串在转换点保留 C 在首个 NUL 处截断的语义，并有单元测试；V0–V3、format-diff、
terminal-diff、排序对照；批次出口 V5。

### BL 侵入式链表替换

- 目标：删除 C `TAILQ` 残留（`tqh_first/tqh_last`、`tqe_next/tqe_prev` 头与项结构），按用法换成 Rust 集合：
  队列 `VecDeque`、顺序集合 `Vec`、按身份移除的小成员表 `Vec<*mut T>`/`Vec<Key>`、同时挂两条链的元素由单一
  所有者持有并以递增序号互相引用、树的子节点 `Vec<Box<_>>`。用户方向（2026-09-27）：“里面tqh_last这种之前C带来的
  list你替换成rust合适的数据结构吧，不只是List，也有可能是更加高效的数据结构”。
- 起点：约 720 处 `tqh_*`/`tqe_*`，31 个文件，9 族（全局 clients、style/format ranges、control 输出块与 pending
  pane、input request、wait-for 队列、pane resize 队列、json members、redraw spans、mode_tree 项）。`LIST`/`SLIST`/
  `RB` 已无残留。
- 约束：遍历顺序（含反向、插入位置）不变；遍历中经回调增删元素的循环逐个按 C 语义处理（索引加复查或快照）；
  `static mut` 头暂保留（B10 收进 server 状态），不跨调用持有其引用。

- [x] **BL.T1** 除 mode_tree 外 8 族（7 个并行切片，共享文件按 hunk 分工）。
- [x] **BL.T2** mode_tree 项列表与 saved 列表（等 BS C1 的 ui 切片完成）。

（2026-09-27 完成：`tqh_*`/`tqe_*` 清零；clients `Vec<*mut client>`（遍历用快照，会移除 client 的循环逐项复查
成员）、style/format ranges `Vec`、control 块 `VecDeque<(u64, block)>` + pane 序号队列 + pending pane id 队列、
input request 由 parser 以 `VecDeque<(u64, _)>` 独占而 client 只存 id、wait-for `VecDeque<*mut cmdq_item>` 与
`Vec<Box<WaitEventItem>>`、resize `VecDeque<PaneResize>`、json enum + `Vec<Box<json_node>>`、redraw spans `Vec`、
mode_tree `Vec<Box<mode_tree_item>>`。出口门禁全绿。）

出口：`rg 'tqh_|tqe_' src` 为 0；raw_ptr_fields、c2rust_unnamed 下降；V0–V3、control/wait-for/osc/resize 上游用例、
terminal-diff、format-diff；批次出口 V5。

### B10 app 根与全局状态

- 目标：client/server 根状态、client 结构、paste buffer、文件流成为 Rust 原生结构，`static mut` 清零。
- 依赖：B9。

类型切片：

- [x] **B10.T1 `client` → `Client`**：M1；tty、IPC peer、环境、按键表、状态栏、覆盖层等字段改拥有型或 ID；
  `flags` 拆成 bitflags 与状态 enum；M6：`session` 指针改 `SessionId`；M7。客户端退出只释放自身。
  （唯一构造 `client::empty()`；字符串 `BString`、`ClientFlags`/`ClientExitType`/`TerminalFeatures`、overlay 为
  `Option<Box<popup_data>>`、session/last_session/pan_window 为 key、keytable 为 `KeyTableRef`、queue `Box`、
  control_state/prompt/redraw_scene `Option<Box>`、environ 拥有、peer 为 `PeerId`；`ModelRegistry` 拥有
  `Box<client>` + pins + 接受序，`references` 删除。）
- [x] **B10.T2 根状态**：全仓剩余 `static mut` 按域用 M8 收进 `CoreState`（或按 B9.P2 决策命名的 `Server`），
  client 角色的全局变量收进 client 角色状态；只读表改 `static`。每个域一个子切片。
  （设计见 `_ref/progress/rust-idiom-migration/b10-root-state.md`：`CoreState` 为唯一角色根，唯一过渡入口
  `current_core()`（适配器 `m8-current-core`，B12 退休），logger 为 `static Mutex` 例外；`libc_bindings` 的 4 个
  foreign static 按 B13 方式提前迁移。）
- [x] **B10.T3 paste buffer 与 client file**：改拥有型存储，保持排序与命名规则。（`PasteStore` 按名拥有 +
  newest-first 序；`client_file` 路径 `BString`、client `ClientKey`。）
- [x] **B10.T4 启动与退出**：`tmux.rs` 的参数处理、socket 路径、daemon/autostart 状态改结构化；
  根对象的 Drop/显式 shutdown 顺序可解释并有测试。（`CoreOwner` 在 bootstrap 创建、driver 接管，fork 前解绑；
  `StartupOptions`、`SocketPathError`、`ServerStartMode`；D9：client exec 不再 `setenv`，原位替换 envp 的
  `SHELL` 后 `execve`，bootstrap 故障夹具同步拦截 `execve`。）

文件切片：

- [x] **B10.F1** `app/server_client.rs`（5.5k 行，按“输入分发 / 重绘 / 消息处理 / 生命周期”拆段）。
- [x] **B10.F2** `app/client.rs`、`tmux.rs`、`server.rs`、`server_fn.rs`、`server_acl.rs`。
- [x] **B10.F3** `app/file.rs`、`file_driver.rs`、`paste.rs` 及测试。
- [x] **B10.F4** `app/core.rs`、`driver.rs`、`endpoint.rs`、`log.rs`、`mod.rs` 及测试。（`CoreHandle` 访问器收敛为
  单一 unsafe 入口 + safe 域方法，core.rs unsafe 55→23。）

（2026-09-28 B10 出口：全仓 `static mut` 0；app 域第一遍完成；`m8-current-core` 消费者登记在适配器账本、B12 退休。
门禁：typecheck 0 warning（含 probe）、fmt、`verify --full` 151/151（含全量单测 1051）、`tests/e2e/bootstrap.sh`、
`identify-lifecycle.sh` PASS、terminal-diff 400/400、format-diff 2479/2479、排序 92/92、layout PASS、ledger 0。
计数：unsafe 3,009→2,958、c_char 2,590→2,208、c_void 613→521、c2rust_unnamed 84→47、c_variadic 19→14。）

出口：全仓 `static mut` 为 0；app 域第一遍完成；M8 过渡访问函数的剩余消费者均登记到 B12。
验证：V0–V3；上游 `server-access server-socket-error cfg-client-lost clear-on-attach buffers`；
`tests/e2e/bootstrap.sh`、`cli-smoke.sh`、`run-pty.sh`、`identify-lifecycle.sh`；多 client 失败清理；批次出口 V5。

### B11 事件、control、process、ipc

- 目标：事件载荷、hook、订阅、control 状态、job 与 spawn 成为 Rust 原生结构；核查已原生的 ipc/runtime。
- 依赖：B10（events 与 control 的纯载荷部分可在 B5 后提前做）。

类型切片：

- [x] **B11.T1 事件载荷 → `enum Notification`**：hook 与 monitor 订阅改拥有型，回调内删除目标或订阅不产生 UAF。
  （`Notification` 为事件值；过渡转换 `Notification::into_event_payload` 登记适配器 `notification-event-payload`，
  B12 退休；hooks/monitor 订阅拥有型、目标为 key。）
- [x] **B11.T2 control 状态**：命令响应、订阅、pause/resume 状态改 Rust 结构；帧格式与顺序不变。
- [x] **B11.T3 job 与 spawn**：job 状态、PID、FD、准备缓冲改拥有型；fork 后子进程路径保持“不分配、不记日志、不进 Tokio/Drop”。

文件切片：

- [x] **B11.F1** `events/*.rs` 及测试。
- [x] **B11.F2** `control/mod.rs`、`notify.rs` 及测试。
- [x] **B11.F3** `process/*.rs` 及测试。
- [x] **B11.F4** `ipc/*.rs`、`runtime/*.rs` 核查剩余 unsafe 并写明不变量；第二遍记 `n/a` 或列入 B13 白名单。
  （白名单 `_ref/progress/rust-idiom-migration/unsafe-whitelist.md`；ipc/runtime 第二遍记 `n/a`，`runtime/census.rs` 除外。）

（2026-09-28 B11 出口：events/control/process 第一遍完成。门禁：typecheck 0 warning（含 probe）、test 1055/1055、
`verify --full` 151/151、e2e `control-disconnect`/`control-backpressure`/`process-spawn`/`pipe-pane-eof`/
`wp7-control-lifecycle` PASS、terminal-diff 400/400、format-diff 2479/2479、排序 92/92、layout PASS、ledger 0。
计数：unsafe 2,958→2,931、c2rust_unnamed 47→20、raw_ptr 211→189、free_fns 26→22、c_char 2,208→2,047、c_void 521→489。）

出口：这些域第一遍完成。
验证：V0–V3；上游 `hooks hooks-after hooks-lifecycle hooks-notify set-hook-B set-hook-E set-hook-R control-*.sh
control-notify-events control-notify-guard pipe-pane run-shell-output if-shell-error`；
`tests/e2e/control-disconnect.sh control-backpressure.sh process-spawn.sh pipe-pane-eof.sh wp7-control-lifecycle.sh`；批次出口 V5。

### B12 签名收口（全仓第二遍）

- 目标：所有文件的对象指针参数改为 `&mut Server`（或拆分后的状态借用）加 ID，`unsafe fn` 清零到白名单以外。
- 依赖：B11。

- [x] **B12.T1 命令上下文**：`CmdCtx` 持有 `&mut Server`、当前 client ID、队列 item 状态；handler 签名统一。
  （按 D11 落地为借用根 `&CoreState` 的 `CmdCtx<'_, '_>`，handler 为 `fn(&Command, &mut CmdCtx) -> CmdResult`。）
- [x] **B12.T2 模式与 format 上下文**：`ModeCtx`、`FormatContext` 通过 ID 查询 `Server`，无长期跨回调借用。
- [x] **B12.F\*** 逐文件第二遍：按附录 A 的批次顺序，每个文件完成 M12、删除剩余 foreign 声明、加 `#![deny(unsafe_code)]`。
  （逐文件 deny 已由 B14.T1 的 crate 级 `unsafe_code = "deny"` 取代；台账 375 done/done、23 done/n/a、123 deleted。）
- [x] **B12.T3 适配器退休**：B0.T1–T3 的变参入口、M8 过渡访问函数全部删除；`no_mangle` 为 0；C 变参定义为 0。
- [x] **B12.T4 方法化与改名**（原则 16）：函数体波中把已取引用/ID 的对象函数移入对应 `impl` 并去掉类型前缀；
  在无并发编辑的窗口按类型族批量做 M13 类型改名（模型对象、队列/查找状态、mode 与 tree 数据、终端值类型等），
  映射表先审后改，旧名不留 `type` 别名。出口：应用代码无 `non_camel_case_types` 豁免（B13 删除的 libc 绑定除外），
  无以类型名为前缀、首参为该类型的自由函数。
  （2026-10-01 用户规则）函数存在门槛：私有方法在本类型内 ≥ 2 处调用；pub 方法在类型外 ≥ 2 处生产调用，或是私有字段
  所必需的访问器；否则内联，除非承担可读性/结构作用（命名主流程阶段、隔离噪音、表达领域规则）。单模块的算法规则留作
  调用方旁的私有函数，不挂到他人类型上；跨模块重复的字段/标志判断提成类型谓词。判定表、改法与示例见
  `_ref/progress/rust-idiom-migration/agent/topics/methods.md`（E13）。

重入规则：调用可能回到 `Server` 的函数前后不持有对象引用，只持有 ID，调用后重新查找；销毁统一延迟到安全点。

（2026-09-28：对象图访问模型与签名形状见 `_ref/progress/rust-idiom-migration/b12-signatures.md`；wave 1 完成
值类型签名与 8 个适配器退休；wave 2 完成根/registry 基础与 peer/job/Notification 适配器退休，进度只记在主题记录。）

出口：应用内部零 foreign 声明、零 `no_mangle`、零 C 变参；除 B13 白名单外全仓 `deny(unsafe_code)`。
验证：V0–V3；批次出口 V5。

### B13 OS 边界与 libc 清零

- 目标：删除 `libc_bindings.rs` 与应用自身的 libc 调用，系统能力经 typed API。
- 依赖：B12（单个类别在其所有调用者已 safe 化后即可提前做）。

| 切片 | 类别 | 替换 |
|---|---|---|
| B13.T1 | 内存与字符串（free、memcpy、strcmp、strlcat、strsep、qsort、ctype 等） | 应已随前面批次消失；清理残余 |
| B13.T2 | fd、socket、fcntl、poll、termios、ioctl、sendmsg/recvmsg、getpeereid、flock | rustix / std / Tokio，配合 `OwnedFd`/`BorrowedFd` |
| B13.T3 | 进程与信号（fork、forkpty、waitpid、kill、killpg、sigprocmask、daemon、setsid） | rustix/nix 与现有 signal-hook-registry；fork 子进程路径为唯一保留的 unsafe |
| B13.T4 | 用户与文件（getpwuid、getgrnam、stdio FILE*、getline、realpath、mkstemp、glob） | nix User/Group、`std::fs`、`BufRead`；glob 按 D6 |
| B13.T5 | 环境变量（setenv、getenv、environ） | `std::env` 读取；进程环境修改按 D9 消除 |
| B13.T6 | 字符宽度与多字节（wcwidth、mbtowc、wctomb、setlocale、nl_langinfo） | 按 D4 |
| B13.T7 | 正则与时间（regcomp/regexec、strftime、localtime_r、tzset） | 按 D5 |
| B13.T8 | fnmatch、getopt、strtonum 残余 | 纯 Rust 实现，差分测试（D6） |
| B13.T9 | OS 类 compat（`fdforkpty`、`getdtablecount`、`getpeereid`、`setproctitle`）与 `osdep_linux.rs` | typed API；`setproctitle` 保留等价行为 |
| B13.T10 | 删除 `libc_bindings.rs`（连同其 ABI 测试）、`xmalloc.rs`、`tests/fixtures/libc_abi.c`；收敛 `platform::os` 白名单 | 白名单每处有 `// SAFETY:` 与测试 |

出口：`src/` 无 `extern "C"` 块（D5 批准的 wrapper 除外，单独列出）；`build.rs` 无原生链接；
Cargo 直接依赖只包含有真实用途的 typed crate。
验证：V0–V3；process/bootstrap/terminfo/PTY e2e；D4/D5/D6 的差分测试；批次出口 V5 加完整上游 151 项。

### B14 治理收尾与最终验证

- [x] **B14.T1 lint**：删除 `lib.rs` 全局 allow 与各域 `#[warn(unused_must_use)]` 豁免；`Cargo.toml` 设 `unsafe_code = "deny"`；
  白名单模块局部 `allow` 并注明原因。
- [x] **B14.T2 特性与依赖**：删除 `c_variadic`、`extern_types`；`allocator_api` 按 D7；删除 `c2rust-bitfields`；
  核对 `nix` 与 `rustix` 是否可合并为一个。
- [x] **B14.T3 格式与 Clippy**：全仓 `cargo fmt`、`clippy -D warnings`；纯格式改动与语义改动分开提交。
- [x] **B14.T4 crate 决策**：默认单 crate；只有 API 窄、无反向依赖、独立测试或依赖隔离收益明确的模块才考虑提取（D10）。
  （维持单 crate：没有同时满足 API 窄、无反向依赖、独立测试收益的模块。）
- [x] **B14.T5 文档**：`README.md`（含“来源”一节）、`AGENTS.md`、`docs/devguide.md`、`tests/README.md`
  与最终代码一致。
- [x] **F1 结构审计**：统计脚本全仓结果满足 §2.1；台账全部 `done` 或 `n/a`；适配器账本为空。
- [x] **F2 行为验证**：V5 debug/release/all-features；上游 151 项完整执行；CLI、PTY、control、process、linked-window、
  多 client、异常输入、信号、FD/内存回收的真实运行。
- [x] **F3 治理验证**：V6 全仓通过；工具链、feature、依赖都有真实用途；README 来源说明准确。
  （F1–F3 证据：`_ref/progress/rust-idiom-migration/evidence/final/F1-F3.md`；release 上游 151 项按 R0 用户决定不重复。）
- [x] **F4 独立门禁**：由未参与实现的只读 reviewer 核对目标、diff、台账与 F1–F3 证据；
  列明真实保留的 unsafe、OS 边界和 nightly 特性，不宣称“零 unsafe”。
  （四轮只读复审，前三轮 REJECT 均修复，第四轮 APPROVE；保留边界见 F1-F3.md“F4 保留边界”。）

### B15 C 常量族与标量残余（2026-10-03 追加，用户：“继续回到rust idiom的任务”）

F4 之后按原则 11、15 与 DRY 复查，C2Rust 留下两类结构性残余，census 没有覆盖：

- **同一 `#define` 每个文件一份**：82 个模块级常量名在 2–15 个文件中各自定义（271 处），部分副本类型不同
  （`FORMAT_NONE` 15 份；`MOUSE_*` 8 份；`PROMPT_*` 7 份；`PANE_STATUS_*`、`SPAWN_*`、`CELL_*` 各 3–6 份；
  `CELL_*` 在 `ui/screen_redraw.rs` 已是 `BorderCellType`，在另两处仍是 `i32`；`PATH_BSHELL` 一份 `&str` 一份 `&CStr`）。
- **C 形态标量**：标志集合用 `i32`（`flags: i32`，59 处）、闭集用 `i32`（`pane_status: i32`、`tag: i32` 等 77 处）、
  0/1 用 `i32`（`border_gc_set: i32` 等 12 处）、`-1` 哨兵（102 处）、`-> i32` 的 0/1/-1 状态码（18 处）。

机械门禁（`tests/source/check.py`，名单在 `tests/source/known/`）：`dup-consts`（模块级同名常量多文件定义）与
`c-scalars`（上述五类）；起点 271 / 268，棘轮只降不升。

- [x] **B15.T1 常量族收口**：每个族在归属模块只留**一个**类型化定义——标志集合为 bitflags（`FormatFlags`、
  `SpawnFlags`、`PromptFlags`、`MenuFlags`、`PopupFlags`、`CmdParseFlags`……），闭集为 enum（`FormatType`、
  `PaneStatus`、`PaneScrollbars`、`BorderCell`……），数值上限保留单个 `const`；所有使用方改用该定义，删除副本与
  承载它们的 `i32` 字段/参数。用户可见值（选项选值、格式输出、线协议）在边界一次转换。
- [x] **B15.T2 标量残余**：0/1 改 `bool`；`-1` 哨兵改 `Option`；0/1/-1 状态码返回改 `bool`/`Option`/`Result`/enum；
  闭集 `i32` 改 enum。真实的外部值保留并在 `known/c-scalars.txt` 写理由：进程退出码与 wait status、线协议字段、
  USDT 探针参数、ncurses 语义、tmux 颜色编码中的 `-1`。
- [x] **B15 出口**：`dup-consts` 名单为空（异名同形的不同概念须改名或写理由）；`c-scalars` 名单只剩带理由的条目；
  `just verify --full` 分段运行 `--report` 退出 0，差分全部 SAME。（2026-10-04 达成：`dup-consts` 0、`c-scalars` 37 条
  均带理由，快照 `b15d-green`，门禁 `_ref/tmp/verify-b15d`。）

切片按“族的定义 + 全部使用文件”划分，同一轮内文件集合互不重叠；跨多族的集中文件（`app/server_client/types.rs`、
`format/types.rs`）随所在轮次的族处理。第一轮（`agent/packs/b15a/`）：FORMAT 族；MENU/POPUP 族；CSI/DEC 参数哨兵；
copy mode 与 `Pane` 布尔；TTY 能力数与 `tparm`；`format/draw.rs` 与 screen writer 局部哨兵。其余族
（SPAWN/LAYOUT/PANE_*、PROMPT/MOUSE、CELL、CMD_PARSE/MONITOR/ALERT、`FindState.index`、mode tree 标签、
`Sessions`/`Modes` 状态码、其余同概念常量）在后续轮次。

### B16 公开字段的 C enum newtype（2026-10-04 追加，用户：“那你继续”；“对这里使用完整的rust newtype的idiom而不是pub”）

B15 之后仍有一类 C2Rust 结构残余：C 的 `enum` 被翻成 `struct Kind(pub u32)` 加 `const KIND_VALUE: Self = Self(n)`
（`TtyCode` 231 个、`MessageType` 41 个、`SortOrder`、`LayoutCellKind`、三个 Prompt 类型等 21 个类型）。字段公开，任何代码
都能构造集合外的值或直接读数值（编译探针：域外 148 处 `.0`/`T(n)`，44 个文件）。

机械门禁：`tests/source/check.py` 的 `c-enum-newtypes`（`pub` 字段的整数 tuple struct，且同文件有两个以上 `Self(..)`
关联常量），名单 `tests/source/known/c-enum-newtypes.txt`，起点 21。

- [x] **B16.T1 完整 newtype**：字段私有；值只来自关联常量；数值只在真实边界进出（线协议、终端字节、表索引、选项选值、
  格式输出），用 `From`/`TryFrom` 或具名方法，并有测试；域外不再有 `.0`、`T(n)`。C 布局壳 `#[repr(transparent)]` 随之删除。
  用户可见值与线协议值不变。常量名的 C 前缀（`TtyCode::TTYC_ACSC`）本批不改。
- [x] **B16.T2 保留**：bison `YySymbolKind`（生成表存储并比较这些整数）在名单里写理由。
- [x] **B16 出口**：`c-enum-newtypes` 名单只剩带理由的条目；`just verify --full` 分段运行 `--report` 退出 0，差分全部 SAME。
  （2026-10-04 达成：名单 21→1（`YySymbolKind`），快照 `b16-green`，门禁 `_ref/tmp/verify-b16`。）

### B17 libc 文本函数内化（2026-10-04 追加，用户：“这一类src/platform/libc_str.rs的c str的转换也应该清理了啊”；“之后你要将这个文件内化掉，不要使用这些函数了，rust native化”）

`platform/libc_str.rs` 用 3 处 `unsafe` 包装 `strerror_r`、`strtod`、`strsignal`。删除该文件，调用方改 Rust 原生写法。

- [x] **B17.T1 错误文本**：`ByteWriter::os_error(Errno)` 用 std `io::Error` 的 Display 去掉 ` (os error N)` 后缀；与 glibc
  逐字节一致（errno 1..=133 摘要测试）。nix `Errno::desc()` 有 20 项与 glibc 不同，不采用。
- [x] **B17.T2 浮点解析**：`platform::parse_c_float` 要求整个输入是一个 C 浮点常量（C locale，含十六进制、`inf`、`nan(…)`）；
  `hex_float_magnitude` 从 `terminal/colour.rs` 移入 `platform` 共用。期望值取自 glibc。
- [x] **B17.T3 信号名**：`-v` 日志改写 `Signal::as_str()`，差异登记 `DIFF.md`。
- [x] **B17 出口**：生产 unsafe 26→23，`unsafe-allowlist` 无 stale；`just verify --full` 分段运行 `--report` 退出 0。
  （2026-10-04 达成：快照 `libcstr-green`，门禁 `_ref/tmp/verify-libcstr`。）

### B18 nix→rustix 与 Errno 收口（2026-10-04 追加，用户：“你先将能换的都给换了”；“这里除了边界意外全面清理Errno，使用Result来处理”）

rustix 有对等 API 的系统调用全部换掉；rustix 明确不提供的进程控制族留在 nix（fork、daemon、setpgid、waitpid、kill/killpg/raise、
`Signal`、`SigSet`/sigprocmask、sigaction，以及 `nix::libc` 的 execve/`_exit`/close_range/system/getpwuid_r），`Pid`/`Signal`
随之只保留 nix 一套类型。领域错误统一为 `io::Result`，`Errno` 只出现在边界：调用处 `?` 转换、std 无 stable `ErrorKind` 的
errno（EIO、ENOEXEC、ECHILD、ELOOP 等）按原始数值比较、私有文件协议里编解码的 errno 数值、测试断言。

- [x] **B18.T0 基点**：rustix 补 `event`/`fs`/`pipe`/`pty`/`rand`/`stdio`/`system`/`thread`；`platform::pty::open_pty`（glibc
  `openpty` 语义）；`ByteWriter::os_error(&io::Error)`，`fatal!` 接受 `impl Into<io::Error>`。
- [x] **B18.T1 替换**：7 片按文件划分（tty/pty 与 termios、uid/server、client/runtime、log/ipc/control/osdep、file、exec、
  jobs）；forkpty（pane 与 job）改为 `open_pty` + nix `fork` + `Pty::login`，删去 `PtyMaster::from_owned_fd` 的 unsafe。
  唯一例外：`app/file/client_file.rs` 在 dup 成功后关闭继承的标准流仍用 nix 的 safe `close`（rustix/std 只有 unsafe 版本）。
- [x] **B18 出口**：`nix` feature 收窄为 `process`、`signal`；生产代码 `rg -w Errno` 只剩边界；生产 unsafe 23→21；
  `just verify --full` 分段运行 `--report` 退出 0。（2026-10-04 达成：快照 `b18-green`，门禁 `_ref/tmp/verify-b18`。）

### B19 xerror 统一错误管理（2026-10-04 用户定方向：“这里引入我的https://github.com/JackDrogon/xerror-rs使用统一化的Error管理”；
范围选“全仓统一（单独批次）”）

设计：[`b19-xerror-design.md`](../_ref/progress/rust-idiom-migration/b19-xerror-design.md)（2026-10-04 定稿）。全局唯一
`crate::Error = xerror::Error<Code>`，全部定义在单文件 `src/error.rs`；按 DDD 草案命名，两层：Category = 限界上下文，
上下文枚举的变体 = kind，聚合在前命名（`MuxError::PaneModal`）（用户："我希望取名字要按照ddd领域模型来"，"macro 太多、
拆解过于稀碎"）；只有一个宏 `contexts!`；error.rs 只依赖 std/`bstr`/`xerror`/`ByteWriter`，可下沉为底层 crate；错误不存
字符串，文本由 `Message` 渲染（"字符串是message，还有kind category等"）；构造、报告、失败分三句写（用户："分开写"）。
D 内部状态与 E 终止原因不进；`fatalx!` 不变量不在本批。

- [x] **B19.T0 基点**：xerror 依赖；`src/error.rs`（`Code`、`Message`、`contexts!`、空上下文枚举）；命令报告出口与 `-v`
  日志行；`CmdError` 过渡桥。
- [x] **B19.T1 目录**：各上下文的 kind，每个上下文一个表驱动 message 字节测试。
- [x] **B19.T2 调用点**：`error_fmt`、预渲染文本错误、A2/C 类型全部改为 typed 错误。
- [x] **B19 出口**：过渡桥与 `error_fmt` 删除；`stringly-errors` 规则归零，`error-deps` 规则通过；`DIFF.md` 登记
  `cmdq_report`；`just verify --full`
  分段运行 `--report` 退出 0，差分全部 SAME。（2026-10-05 达成：快照 `b19-green`，门禁 `_ref/tmp/verify-b19`；与设计的
  出入见设计文档 §8。）

### B20 `cmd_parse` 手写递归下降（2026-10-05 用户定方向：“那你手写递归下降吧，并且要保证和c的效果100%解析上兼容，
但是要尽量rust native化，并且度量性能”；嵌套选“嵌套用显式栈”；“必要的时候parser可以拆解到src/command/parser/文件夹”）

bison 表驱动 LALR（9 张表 + `yyparse` 骨架 + 按规则号的 `reduce`）换成手写递归下降：一个 token 的 lookahead，
`{ }`、单行与多行 `%if` 是堆上显式帧栈里的帧，不用原生递归。为与 tmux 逐字节一致，解析器另记 bison 栈应有的高度，
在同一 token 报 `memory exhausted`；有副作用的动作（赋值、`%hidden`、`%if` 作用域）在读下一个 token 之前执行。
证据与兼容性要点见 [`_ref/progress/cmd-parse-rd/README.md`](../_ref/progress/cmd-parse-rd/README.md)。

- [x] **B20.T0 兜底**：在旧实现上补特征测试（转录加约 100 条语法边角、写回行号；7 种嵌套形状的栈上限两侧；
  赋值时机；命令丢弃），全绿后才改实现。
- [x] **B20.T1 实现**：`src/command/parser/`：`lexer.rs`（`Lexer`、`Source`、`Token`）、`grammar.rs`（`Parser` 与
  `Statements`/`Commands`/`Condition` 帧）、`tree.rs`（别名展开与构建）、`mod.rs`（`Context` 与入口）。入口改为
  `CmdList::{parse, parse_config, parse_config_file, from_arguments}`、`CommandQueues::parse_and_append`、
  `Message::capitalized_message`；`CommandParseInput` 去掉无人读取的 `core`，`queue_item`/`fs` 改为 `item`/`target`。
- [x] **B20 出口**：解析测试 31/31；旧表驱动副本对新实现的差分 0 不一致；release 下性能不退化；
  `just verify --full` 分段运行 `--report` 退出 0。（2026-10-05 达成：快照 `b20-green`，门禁 `_ref/tmp/verify-b20`。）

## 8. 待决策事项

| # | 事项 | 建议 | 最迟决定 |
|---|---|---|---|
| D1 | 新增基础依赖 | **已决定（2026-09-26）**：引入 `bitflags =2.13.2`、`bstr =1.13.1`（仅 `std` feature）、`smallvec =1.16.2`（仅热路径）；错误类型手写 enum，不引入 `thiserror`；registry 复用 `ModelRegistry`，不引入 `slotmap` | R0.4 |
| D2 | 字节串表示 | **已决定（2026-09-26）**：内存中 `Vec<u8>`/`BString`，借用 `&[u8]`/`&BStr`；`CString`/`CStr` 仅在 OS 与 NUL 结尾边界；`BStr` 的有损 `Display` 仅用于日志。约定写入 `docs/devguide.md` | R0.4 |
| D3 | `cmd_parse` 是否改递归下降 | **已决定（2026-10-05 用户：“那你手写递归下降吧”）**：手写递归下降，嵌套用堆上显式帧栈，保留 bison 栈上限与动作时机；不引入解析库（winnow 等经调研不采用）。实施见 B20 | B20 |
| D4 | 字符宽度 | **已决定（2026-09-30 用户：“还是选择B吧，我感觉其实是B更加符合unicode的规范吧”）**：`unicode-width` 0.2（Unicode 17）取代 glibc `wcwidth`，tmux 覆盖表与 `codepoint-widths` 仍先查，crate 返回 `None` 时沿用 tmux 规则（C1 为 0、其余 1）；`mbtowc`/`wctomb` 改纯 Rust UTF-8 编解码，去掉 `setlocale`。实测（`_ref/tmp/wcwidth-diff/`，glibc 2.43 对比 0.2.2）差 60,030 个码点，其中已分配字符 95 个，其余为未分配码点（宽区块默认 2、默认可忽略默认 0）；B13.T6 实施时逐类登记 `DIFF.md` 并补测试 | B13.T6 前 |
| D5 | POSIX 正则、strftime/localtime、locale | **正则已决定（2026-09-30 用户选推荐项）**：`regex::bytes` 取代 `regcomp`/`regexec`（format `m/r`、`s///`、copy mode、pane 搜索）；按 POSIX 无 `REG_NEWLINE` 配置（`.` 匹配换行），`REG_NOTBOL` 用 `find_at`，设编译大小上限；编译失败保持 C 结果（`s///` 返回原文、`m` 为 0）；分支优先级（leftmost-first）、模式内反向引用等差异经固定 glibc 差分后逐条登记 `DIFF.md`。ripgrep（`_ref/code/ripgrep`，2026-08-04）同样不做 POSIX 兼容（FAQ：“never was, isn't and never will be POSIX compatible”），只用 Rust 语法、Unicode 常开且不看 locale、关闭八进制语法让 `\1` 报“不支持反向引用”、加大小上限，可选 PCRE2（C 库）兜底；Soma 不引入 PCRE2。**时间已决定（2026-09-30 用户：“那选择T2吧”）**：`jiff` 负责本地时间与时区（`TZ`、系统 zoneinfo、`%Z` 缩写），`pure-rust-locales`（glibc localedata）按 `LC_ALL`/`LC_TIME`/`LANG` 提供 `LC_TIME` 名称与 `%c/%x/%X/%r` 模板，Soma 自写 glibc 语义的 strftime 格式化器（flags `-_0^#`、宽度、E/O、未知转换原样输出），去掉 `tzset`/`setlocale`/`localtime_r`/`strftime`；以固定 glibc 差分测试验收（C、en_US、zh_CN、de_DE 等 locale 与多个 `TZ`） | B13.T7 前 |
| D6 | fnmatch、getopt、glob | fnmatch 与 getopt 纯 Rust 移植并差分测试；**glob 已决定（2026-09-30 用户选推荐项）**：复用 `platform/fnmatch.rs` 自实现 `source-file` glob（逐段 `read_dir`、前导 `.` 需显式、按字节排序、不做 `~`/花括号展开、无匹配走 NOMATCH，支持非 UTF-8 路径）；`getdtablecount` 改为计数 `/proc/self/fd` 目录项 | B0.F2 / B13.T4 |
| D7 | `allocator_api` 与可失败分配契约 | **已决定（2026-09-30 用户：放弃可失败分配）**：OOM 走 Rust 默认分配失败处理（abort），删除 `allocator_api` 特性与可失败分配路径及其故障注入测试；B14.T2 实施时同步修改 `DIFF.md` 的 OOM 契约 | B14.T2 |
| D8 | `malloc_trim` | **已决定（2026-09-30 用户：“选择M1，感觉没必要了”）**：删除 `server_handle_tidy_due` 中的 `malloc_trim(0)` 及其声明；std 无 trim API，不为此换分配器；无用户可见行为变化（仅长时运行 server 的 RSS 回落不同），登记 `DIFF.md` 一行说明 | B13.T1 |
| D9 | 进程环境修改（setenv） | 改为显式环境传给子进程，不再修改自身进程环境 | B10.T4 |
| D10 | crate 拆分 | 默认不拆 | B14.T4 |
| D11 | 根状态与 ctx 的所有权 | **已决定（2026-09-29 用户：“我需要使用Arc，因为之后会改成多线程支持”）**：根 `CoreState` 由 `Arc` 拥有；每次调用仍借 `&CoreState` 或借用型领域 ctx（`CmdCtx<'a>` 等），不按值传 `Arc`，只在需要长期持有处克隆；registry 内对象不持根（至多 `Weak`，强引用会成环）；裸指针 `CoreHandle` 在 S16 删除。`RefCell`/`Cell`/`Rc` 换成线程安全原语属于之后的多线程改造，需先定并发模型（按 store 加锁或按线程拥有 + 消息） | B12 S16 |
| D12 | 根与 registry 上领域方法的归属、文件与内容对应 | **已决定（2026-09-30 用户：“不只是这个CopyModeState，很多文件内容和文件配不上啊”，选“领域视图类型”）**：`CoreState`/`ModelRegistry` 不再在各领域文件里写 `impl`；各领域在自己的目录定义借用视图类型（`core.sessions() -> Sessions<'_>`、`core.panes()`、`core.clients()`、`core.client_files()`；`registry.winlinks()` 等），领域方法写在视图类型上；`CoreState` 只持有各领域 store 与少量根操作（`app/core*`），`ModelRegistry` 的通用存取留在 `mux/model*`。文件只放其名字所指的内容：大状态拆成以文件命名的子类型再组合（copy mode：`CopyCursor`/`CopySelection`/`CopySearch`…），模式专用编排用包装上下文（`CopyCtx<'a>`）而非给共享 `ModeCtx`/`Grid` 加方法。审计 `_ref/progress/rust-idiom-migration/layout/layout-audit.md` | B12 布局波次 |

未决定前，相关切片不得开始；决策结果写入进度记录，影响用户可见行为的写入 `DIFF.md`。

## 9. 风险与停点

| 风险 | 应对 |
|---|---|
| 热路径表示变化导致性能退化 | B1–B3、B9 做 A/B；退化超过噪声时在同批次解决或回退该切片 |
| 回调重入与借用冲突 | 只持 ID、调用后重新查找、销毁延迟到安全点；不以 `RefCell` 或 unsafe 绕过 |
| linked-window 与延迟销毁语义被破坏 | B9.P1 契约测试先行，任何失败阻塞 B9 |
| 分配器混用 | M1 要求一次覆盖全部分配点；resource probe 与 allocation 测试 |
| 字节语义丢失 | 禁止 lossy 转换；非 UTF-8 用例进入每个涉及字符串的批次 |
| 适配器长期滞留 | 账本记录退休批次；批次出口检查 |
| 大文件并发冲突 | 大文件按段串行；类型切片期间冻结其消费方的文件切片 |
| 他人未提交改动 | 不覆盖、不回滚、不卷入提交；目标区冲突时停止该切片并报告 |

停点：出现无法解释的行为差异、生命周期或分配器风险、目标区与他人改动冲突时，停止扩大修改，保存失败证据，
只撤回本切片自己的改动；需要改变产品语义或既定边界时，先更新决策并取得授权。

## 10. 提交策略

- 每个切片（或切片内一个可验证的子步骤）是一个检查点；只在用户明确授权时提交。
- 只 stage 本切片的 hunks；纯格式、改名（M13）与语义改动分开提交。
- 不自动 amend、push 或创建 PR；不使用 `git add -A` 卷入无关改动。

## 附录 A：文件—批次归属表

路径相对 `src/`。“批次”指该文件第一遍所在批次；除标注 `n/a` 的文件外，第二遍均在 B12。
单元测试都在被测文件的 `mod tests` 内（2026-09-26 已并回全部 `*_tests.rs`），随文件归属。
R0.3 生成台账时以本表为准；执行期间新增或删除的文件在台账中登记。

| 批次 | 文件 |
|---|---|
| B0 | `platform/{mod,base64,bytes,cstr_key,opaque,xmalloc,alloc_failure_harness}.rs`；`platform/compat/{vis,unvis,strtonum,getopt_long,recallocarray,getprogname}.rs`；`app/log.rs`（仅日志 API 类型切片，文件第一遍在 B10） |
| B1 | `terminal/{utf8,utf8_combined,colour,attributes,style,hyperlinks}.rs`；`config/key_string.rs` |
| B2 | `terminal/{grid,grid_reader,grid_view,screen,screen_write}.rs` |
| B3 | `terminal/{input,input_keys,tty,tty_term,tty_keys,tty_acs,tty_draw,tty_driver,tty_features,mod}.rs`；`terminal/terminfo/{mod,tparm}.rs`（核查，第二遍 `n/a`） |
| B4 | `config/{options,options_table,key_bindings,cfg,mod}.rs`；`environment/mod.rs` |
| B5 | `command/{arguments,cmd,cmd_parse,cmd_queue,cmd_find,mod}.rs` |
| B6 | `command/cmd_*.rs` 中除 `cmd_parse`、`cmd_queue`、`cmd_find` 外的 61 个 handler 文件（分族见 B6） |
| B7 | `ui/{mode_tree,menu,popup,prompt,prompt_history,status,screen_redraw,window_border,sort,window_buffer,window_client,window_clock,window_copy,window_customize,window_panes,window_switch,window_tree,mod}.rs` |
| B8 | `format/{mod,draw,regsub,json,fuzzy}.rs` |
| B9 | `mux/{window,session,model,mod,layout,layout_custom,layout_set,resize,names,alerts,spawn,window_visible}.rs` |
| B10 | `app/{server_client,client,tmux,server,server_fn,server_acl,file,file_driver,paste,core,driver,endpoint,log,mod}.rs` |
| B11 | `events/{mod,hooks,monitor,payload}.rs`；`control/{mod,notify}.rs`；`process/{mod,proc,job,job_driver,exec,pane}.rs`；`ipc/{mod,codec,owned,transport}.rs`（核查，第二遍 `n/a`）；`runtime/*.rs`（核查，第二遍 `n/a`） |
| B13 | `platform/{libc_bindings,osdep_linux}.rs`；`platform/compat/{fdforkpty,getdtablecount,getpeereid,setproctitle,mod}.rs`；仓库根 `build.rs` |
| B14 | `lib.rs`、`main.rs`；仓库根 `Cargo.toml`、`rust-toolchain.toml`、CI 与文档 |

## 附录 B：执行入口

1. 阅读 §1–§6，核对工作树、授权与 D1/D2 决策状态。
2. 执行 R0.1–R0.5。
3. 按 §7 的批次和依赖推进；每个切片结束时更新台账、适配器账本和证据。
4. 进度、命令、失败与验收写入 `_ref/progress/rust-idiom-migration/`；正式契约修改进入仓库文档。
5. 本计划交付时所有复选框未勾选：写完计划不等于完成迁移。

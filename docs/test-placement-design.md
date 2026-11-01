# 单元测试归位设计

把单元测试放回被测代码所在的 crate，每个上下文 crate 跑自己的测试；不再有任何 crate 为了跑测试把整棵源码树再编一遍。
进度与证据：[`_ref/progress/test-placement/`](../_ref/progress/test-placement/README.md)。

## 1 问题

`soma-unit`（`tests/unit/`，crate 根 `src/unit.rs`）把 22 个上下文的源码——生产约 20.7 万行、单元测试约 16.7 万行——再编成
一个 crate 跑全部单元测试；上下文 crate 都是 `test = false`。代价：

- 生产代码编两遍；改一个上下文的一行，37 万行的单 crate 整个重新检查、重新代码生成。
- 单 crate 的增量缓存与体量成正比：一个带代码生成的变体约 0.96 G；同一份源码按 check / clippy / 测试可执行 / doctest rlib、
  默认与 all-features、`-p` 与 `--workspace` 各编一份，`target/debug` 里 soma_unit 占 48%（2026-10-25 冷重建后 4.0 G / 8.3 G），
  `target/probe` 占 45%。
- parser bench（`benches/parser.rs`）用 `#[path]` 把整棵树又编了一遍。

P4 决定 3 当时的理由是“3421 个测试里 2424 个经 `test_core()` 用到上层，搬走要大面积公开内部、dev-dependency 回环会有两份类型”。
取证表明这不是约束，而是两个可以修的问题（`_ref/progress/test-placement/evidence/`，ast-grep 规则在同目录 `rules/`）：

1. **夹具只在组合根**。借用包本来就能在下层装配：`MuxBorrow::new(MuxBorrowInit { … })` 的 8 个输入（`MuxState`、
   `ProcessState`、`DeadlineState`、`ConfigGlobals`、`PaneScreenStore`、宽度表、`DeferredFrees`、`PendingWork`）全部定义在
   mux 或它的下层，且各有 `new()`/`Default`；只是没有人写下层夹具，测试就都去拿 `test_core()`。mux 测试借上层只为搭模型的调用：
   `server::session_lifecycle::create_session` 14 处、`server::pane_create::add_pane` 15 处、`session_links::attach`、
   `set_link_window` 等。
2. **测试不在被测对象旁边**。DDD 把编排从 mux/ui 搬到 server/command 时，测试留在了数据类型的文件里：mux 文件里的测试在测
   `server::layout_fix::fix_panes`、`window_resizes::resize_window`、`window_lifecycle::destroy_pane`、`session_lock::handle_deadline`、
   `command::pane_lifecycle::dispatch_lifecycle`；ui 文件里的测试在测 `server::window_menu`、`pane_mode::reset_pane`、
   `pane_prompt::clear_prompt`、`command` 的 `set_pane_prompt`。

dev-dependency 回环只在下层测试依赖 app 时出现；夹具分层以后，上层测试 dev-depend 的是下层 crate 本身，同一份类型。

统计（`test-reach.txt`）：3264 个单元测试里只有 648 个现在就能在自己的 crate 编译；kernel（131）、deadline（3）、resource_probe（1）
完全自洽。

## 2 原则

1. 测试与被测代码同文件、同 crate（`#[cfg(test)] mod tests` 在文件末尾，规则不变）。**被测对象是断言所检查的那个契约的
   所有者**：断言检查的是 server 用例的效果，测试就属于 server 定义该用例的文件。
2. 每个 crate 只用自己与自己的依赖测试。测试一旦在自己的 crate 里编译，往上够就是编译错误——分层由编译器保证，不需要新 checker。
3. 夹具分层：每层的 `test_support` 只用本层与下层，构造本层的借用包与模型对象；上层夹具组合下层夹具。
4. 需要完整 `CoreState` 才成立的测试（组合根、角色 driver、析构顺序、角色信号）只在 app。`test_core()` 只给 app 用。
5. 没有任何 crate 编译别的 crate 的源码来跑测试。

## 3 每个测试归哪

对每个测试按顺序判定：

| 情况 | 处理 |
| --- | --- |
| 只用本 crate 与其依赖 | 不动 |
| 断言检查的是上层用例的效果（调 server/command/ui… 的函数并检查其结果或副作用） | 移到定义该用例的文件的 `mod tests`；名字不变 |
| 只是借上层搭状态（`create_session`、`add_pane`、`attach`、`test_core().mux_borrow()` 等） | 换成本层夹具，断言不动 |
| 被测契约跨多个上层上下文 | 移到这些上下文的最低公共上层；只有 `CoreState` 能搭出的场景移到 app |

断言一律不改：迁移只改 setup 与位置。若某个测试换成本层夹具后断言不再成立，说明它测的其实是上层用例，按第二行处理。

## 4 夹具

- 每层一个 `<层>Fixture`（如 `MuxFixture`），放在该上下文已有的 `test_support.rs`：字段私有，拥有该层借用包需要的状态段，
  `borrow()` 返回借用包；模型构造方法只调本层的数据步骤（mux 用 `Sessions::register_session` + `finish_session_creation`、
  `Windows::register_window`…、`Panes::register_pane` + `finish_pane`）。不复制上层编排：mux 层建的 pane 没有 `PaneUi` 记录，
  因为 mux 本就不读 UI。
- 上层夹具 = 下层夹具 + 本层状态段（例如 server 夹具持有 ui 夹具与 `ServerState` 等），只暴露所需方法。
- 可见性沿用 runtime/slots 的做法：`#[cfg(any(test, feature = "test-support"))] pub mod test_support;`，crate 的 `[features]`
  声明 `test-support`（并传递打开依赖的 `test-support`），上层在 `[dev-dependencies]` 里打开。普通构建不含夹具；
  `cargo build --bin tmux` 不受影响（resolver 2 只在构建测试目标时启用 dev-dependency 的 feature）。
- 现有 item 级 `#[cfg(test)]` 访问器（`tests/source/known/cfg-test-on-mod-only.txt` 的 25 条）在所属 crate 变成外部依赖后对上层
  测试不可见：随所在层迁移逐条处理——上层测试移回所属 crate，或改为 `cfg(any(test, feature = "test-support"))`。
- 别的 crate 的测试用到的 `pub(crate)` 项不为测试放宽（同 runtime 外提的裁定）：在 `test_support` 里加一个有名字的夹具函数
  转调它，调用点改调夹具（T0：`kernel::test_support::pack` 代替 `CharacterTable::pack`）。编译器会把这类接缝逐个报出来。
- `key_type!` 生成的 `from_parts` 跟随声明方：`cfg(any(test, feature = "test-support"))`，所以声明 key 的 crate 的 `test-support`
  也打开它（kernel 的 model key、runtime 的 `ResourceId`）。
- 被测机器带挂起协议时（parser 的 `NeedFormat`、`NeedAlias`、`EmitDiagnostic`），本层夹具就是这个协议的又一个应答方：
  `parser::test_support::ParserFixture` 用测试给定的值回答（逐条脚本化的条件真值、别名表），不复制上层的应答策略（format 求值、
  config 别名查找、队列输出），没有脚本的条件直接失败。生产里的两个应答方（command 的同步驱动、events 的 `HookParser`）应答策略
  不同（条件按哪个目标求值、诊断去哪），共享的只是 `loop/match` 外壳而不是同一事实源，所以不把循环收进 parser。断言上层应答策略
  的测试（条件按显式目标或 client 求值、verbose 输出进 view mode、驱动的别名日志、准入时借用活单元）搬到 `command/parser/entry.rs`
  （2026-10-26，LIA-270）。
- 整树 crate（soma-unit、soma-reach、parser bench）把这些源码当模块编译，却没有各 crate 的 `test-support` feature；workspace 的
  `unexpected_cfgs` 用 check-cfg 声明 `feature = "test-support"` 这个取值，它们不报警告，打错的 feature 名仍报。
- 不属于任何层的测试进程工具（在子进程或沙箱里单独重跑一个测试的 `ChildTest`、仓库根 `repo_root`、fork 子进程所有权与信号屏蔽、
  分配计数与 fork 后分配陷阱）放在独立 crate `crates/soma-test-harness`（2026-10-26，LIA-289）。原先分别在 runtime 的夹具和
  process 的 `test_support` 里，platform 迁出时编译器报出它们够不着：platform 不依赖 runtime，process 在 platform 之上，而这些工具只用
  std、nix、rustix。它只进测试构建：开发依赖，或只由本包 `test-support` 打开的可选依赖（`check.py` 的 `harness-edge`）。fork 感知分配器
  由每个用到陷阱或计数的测试二进制在 crate 根声明为 `#[global_allocator]`，库不替进程选分配器；没声明时这两样直接失败。
- 起一个角色 driver 不等于在测角色循环。process 的 job 测试借 `RoleDriver` 只用到它的 job 路径（`ProcessIo`、排空 SIGCHLD 计数的
  信号轮、数据事实与任务 join 轮、job 事件轮、等待进展、任务准入、关停），所以 `process::test_support::ProcessFixture` 照 runtime
  `EndpointHarness` 的形状持有这些状态段（`Process`、`JobRegistry`、`IoResources`、任务集、data entry、ready 队列、job 事件通道、
  `SignalReceivers`），方法只调 runtime 与 process 的生产步骤，不复制 app 的其它轮次。断言 server 准入与快照、app 信号回调的测试
  按 §3 搬到 `server/{server_io,job_launch}.rs`、`app/driver.rs`；整测试搬，不拆（2026-10-26，LIA-270）。
- 上层用例借用的夹具放在用例所在层：config 的 `finish_loading` 驱动的是 command 的启动完成，搬到 `command/test_support.rs`；
  `install_non_command_defaults` 只装 schema 默认值，留在 config 并改收 `&ConfigGlobals`，command 原有的同名实现改为转调它
  （2026-10-26，LIA-270）。
- 下层定义的端口，本层测试不能靠上层实现来跑。emulator 迁出时编译器报出：detached 写屏（无 pane）也要经 ui 的 `ScreenDispatch`，
  因为 C `screen-write.c` 里属于写屏本身的规则（`wp == NULL` 的提前返回、`should_draw_lines`、光标钳制、`initctx` 骨架）被放进了
  端口实现。先把这些规则收回 `WriterDispatchState`，`ScreenOutput` 只在 pane 目标时调用（LIA-323），再给 emulator 夹具一个
  全部 `unreachable!` 的输出端口：detached 测试若碰到端口就直接失败，不另写一份 ui 规则（2026-10-26，LIA-271）。
- emulator 夹具 `EmulatorFixture` 持有写屏与 paneless 解析需要的状态段（屏幕仓库、`EmulatorState`、deadline、process、buffer、
  宽度表/字符表/超链接仓库），设置值由测试直接给 `EmulatorSettings`，不经 config→server 的设置维护。经 server 建出真实 pane 的
  `PaneFixture`、要根的 `ScreenOptions`/`render_with_core` 等搬到 app 的测试夹具；用它们的测试按 §3 走：经
  `server::pane_input::parse_buffer` 的搬到 `server/pane_input.rs`，经 `UiBorrow::with_pane_writer` 与 `ScreenDispatch` 输出的搬到
  `ui/screen_dispatch.rs`，整模块搬，名字不变（2026-10-26，LIA-271）。
- 搬上去的测试若碰到 emulator 的私有项（私有类型 `InputState`、`pub(super)` 的请求步骤、`ScreenWriter` 的私有字段），按上一条的
  “有名字的夹具函数”处理，但转调函数要写在被转调项旁边（私有字段与类型只在本文件可见），以 `cfg(any(test, feature =
  "test-support"))` 门控，再经 `input` 与 `test_support` 重导出：`parser_at_ground`、`link_palette_request`、`queue_reply`、
  `reply_queue_is_empty`、`ScreenWriter::flush_collected_row`，以及原本写在 `mod tests` 里、别的 crate 测试也要用的
  `ReplyCapture`/`PendingInput` 实现。断言检查的事实不变时，断言表达式可以改经这些函数读取（2026-10-26，LIA-271）。
- emulator 翻转时编译器报出另一个方向的接缝：上层测试用到 emulator 的 43 个 `pub(crate)` 项（155 处，多为搭场景的 grid/screen
  写入）。按上上条处理：转调函数按 emulator 的源模块分组放在 `test_support` 的 `grid`、`screen`、`pane_screens`、`screen_write`、
  `screen_output`、`hyperlinks`、`input` 子模块，每个只调用同名项；元素类型仍是 crate 私有的读取（`Screen::write_list`）只转调调用点
  实际断言的事实（`write_list_is_empty`）。被测对象本身就是 emulator 函数的测试不转调，按 §3 搬回 emulator
  （`ScreenOutputCommand::capture_rows`、`BorderCellType::set_box_cell` 各一个）（2026-10-27，LIA-271）。
- mux 夹具 `MuxFixture` 持有 `EmulatorFixture` 加 mux 状态段；`bare()` 与空根一样不装选项默认值，`new()` 装全部非命令默认值（经夹具建
  pane 时要用）。只借根拿 mux 值、或只在 Given 用上层用例搭场景的测试改用夹具与 mux 数据步骤；`PaneFixture` 的模型由夹具
  `linked_pane()` 建同一份，经 server 解析的写屏改为无 pane 目标的解析写进 base 屏（`write_base`）。只用到角色 driver endpoint 路径的
  测试换 runtime `EndpointHarness`。被测对象是下层值的测试下沉（`PaneIo` 的 pipe 转发到 process）（2026-10-27，LIA-272）。
- 只为测试转调 `pub(crate)` 项时，转调函数直接写在本层 `test_support` 里、按定义类型分组（`mux::test_support::model_registry::…`），
  接收者作第一个参数；只有读私有字段或要点名未导出类型时才写在定义处的 `test_hooks`。crate 私有的类型不能出现在转调接口里，
  转调改收它的来源（`PaneRecordsMut` 的两个转调收 `&mut ModelRegistry`）（2026-10-27，LIA-272）。
- 断言要点名 crate 私有错误类型的变体、而该类型所在模块是 `pub` 的（改 `pub` 就放宽了生产可见性）时，`test_support` 里写一个
  同名、逐变体对应的镜像类型，转调用穷尽 `match` 映射，原类型加变体时转调编译失败。断言文本不变
  （`format::test_support::format_start_state::PendingEnqueueError`）（2026-10-28，LIA-274）。

## 5 迁移方式

- **自下而上，一次一层**。一层的全部测试满足 §3 后，在同一步里：该 crate 去掉 `test = false`；`src/unit.rs` 的 `mod X;` 换成
  `use soma_X::X;`（与上下文 crate 根的写法相同；独立 crate runtime、text、terminfo 是 `use soma_X as X;`），soma-unit 加普通依赖
  `soma-X` 并在 `[dev-dependencies]` 打开 `soma-X/test-support`（ipc-boundary 的测试 HIR 用 test profile 构建，开发依赖与它们的
  feature 自动生效，不另列；2026-10-26 前是手抄一份 feature 清单），justfile 的 `context_unit_tests` 加 `-p soma-X`。这几件事必须同一步，否则这一层的测试要么跑两遍、要么有的没跑。
  测试名不变（crate 根的 `pub mod X` 保留路径前缀），只有 nextest 的 binary id 从 `soma-unit` 变成 `soma-X`。
  `src/reach.rs` 不动：死代码检查始终编整棵树。
- **顺序约束**：一个上下文改成外部 crate 前，它依赖的上下文必须已经是外部 crate，否则 `soma-unit` 里出现两份类型。这是
  `crates/soma-<ctx>/Cargo.toml` 依赖图上的拓扑序，不是一条线：kernel 之上，deadline 与 resource_probe 不依赖 platform，所以和 kernel
  一起在 T0 迁出；其余大致为 platform → language、queue、parser、config、buffer、process → emulator → mux → tty → client → format
  → events → ui → control → server → command → connection → app。
- **接缝分两个方向统计**：本层测试够到上层（`just check-crate-tests soma-X`，翻转前就能数），和上层测试够到本层的 `pub(crate)` 项
  （只有本层变成外部 crate 后 soma-unit 才报出来）。规划一层时先在工作树里临时翻转、跑一次 `just check-crate-tests soma-unit`
  取后一个方向的清单，再撤回翻转，两个清单一起排卡；emulator 这层只数了前一个方向，翻转时才多出 155 处（2026-10-27，LIA-271）。
  取清单前先让本层夹具与中转模块在翻转后可见：导入失败会遮住后面的调用（mux 首次 485 处里约 110 处是导入失败，放开后 379 处，
  并多出 3 个原先被遮住的项）。“调用点 → 定义处”用 `just typecheck` 的完整诊断取（2026-10-27，LIA-272）。
- **每步不变量**：测试名集合与总数不变（`just test-list` 与 `just test-list-probe` 迁移前后各取一份，按测试名排序后 diff 为空；
  搬到别的文件的测试只换模块路径，diff 只能是这类改名）；断言不改；只改 setup 与位置；改了夹具的测试按卡抽样变异；
  全量 `just verify --full` 通过。
- app 迁完后 `soma-unit` 不再含测试，删除其测试职责（§6）。

## 6 soma-unit 的另两个职责

- **跨 crate 死代码**。rustc 的 `dead_code` 只在单个 crate 内分析，跨 crate 的 `pub` 一律视为在用；“项只在被别的 crate 使用时才
  `pub`”今天靠整棵树编成一个 crate（存活根 `pub fn run()`）让多余的 `pub` 以死代码告警暴露。编译器没有别的跨 crate 可达性分析，
  所以保留一个整树 crate 只做这件事：`tests/reach/`（package `soma-reach`，crate 根 `src/reach.rs`），`test`、`doctest`、`bench`
  都关，只被 check 与 Clippy 编译（不做代码生成、不含 `cfg(test)`）；all-features 下的死代码只有 `just lint` 查得到，所以 lint 照常覆盖它。
  它是一个 check 变体，不是测试。**它必须先于 T0 就位**（T0a）：一层一旦改成外部 crate，就不在 soma-unit 的非测试构建里了，
  它多余的 `pub` 不再暴露；所以 T0a 把整树非测试构建交给 soma-reach，soma-unit 的 crate 根加 `#![cfg(test)]`，只在测试构建里有内容。
  考察过的替代：`unreachable_pub` 只查从 crate 根不可达的 `pub`，不查无人使用；warnalyzer（读 rust-analyzer 的 SCIP 索引，
  最后提交 2024-09）与自写 SCIP 引用计数都以 rust-analyzer 的名字解析为准，宏展开与 cfg 组合下不如编译器的 `dead_code` 可靠，
  后者还要另维护一个 checker。
- **ipc-boundary 的 typed HIR**。T0a 起非测试的 4 种配置打印 soma-reach，测试的 4 种仍打印 soma-unit；
  随各层迁出，测试 HIR 改为逐 crate 打印（`cargo rustc -p soma-<ctx> --lib --profile test`，feature/cfg 组合不变），
  T9 时不再依赖 soma-unit。测试配置用 test profile 而不是 `--lib -- --cfg=test`（2026-10-26）：后者不带开发依赖，只能手抄开发依赖的
  feature，只作开发依赖的 `soma-test-harness` 也无从加入（实测 soma-unit 的测试 HIR 因此报 `unresolved import soma_test_harness`）；
  test profile 把 lib 编成单元测试 harness（`--test`，即 `cfg(test)`），开发依赖与其 feature 和 `cargo test` 一致。

## 7 parser bench

改为普通依赖：根 package 的 `[dev-dependencies]` 打开 `soma-command/test-support`，bench 经公开入口
（`command::parser::parse_config`、`CommandParseInput`、`CoreState::new`）调用，删除 `#[path]` 整树引入。若某个入口不是 `pub`，
在 command 迁移那一步决定：公开为 bench 所需的最小入口，或把 bench 移进 `soma-command` 自己的 `benches/`。

## 8 工具与文档随迁移更新

- `just test-lib`：从 `-p soma-unit` 改为各上下文 crate 的 `--lib`（逐步加入已迁移的 crate）；`just test` 与 verify 的
  `--workspace` 不变。新增 `just test-list`（nextest 列出测试名）供每步名单对照。
- `tests/source/check.py`：`src/unit.rs` 的归属、`WHOLE_TREE_PACKAGES`、按整树假设写的规则路径；`known/cfg-test-on-mod-only.txt`。
- `tests/source/ipc_boundary.py`（§6）、`crates/AGENTS.md` 的“单元测试在 soma-unit”一段、根 `AGENTS.md` 代码定位表、`tests/README.md`、
  `README.md` 工程布局、各上下文 `Cargo.toml` 的 `test = false` 注释。

## 9 阶段

| 阶段 | 内容 | 验收 |
| --- | --- | --- |
| T0a | soma-reach 承担整树死代码检查与非测试 HIR，soma-unit 只剩测试构建（§6） | 在 kernel 加无人用的 `pub fn`，typecheck 因 soma-reach 告警失败；ipc-boundary 通过；全量 verify |
| T0 | 名单工具 `just test-list`；kernel、deadline、resource_probe 迁出（已自洽，只做 §5 的切换与 `test-support`） | 三个 crate 各跑自己的测试；名单前后相等；全量 verify |
| T1 | platform、language、queue、parser、config、buffer、process | 同上 |
| T2 | emulator | 同上 |
| T3 | mux（夹具 `MuxFixture`；上层用例测试移到 server/command） | 同上 |
| T4 | tty、client | 同上 |
| T5 | format、events | 同上 |
| T6 | ui | 同上 |
| T7 | control、server | 同上 |
| T8 | command、connection、parser bench | 同上 |
| T9 | app；删除 soma-unit；ipc-boundary 测试 HIR 全部逐 crate；文档 | `soma-unit` 不存在；全量 verify |

每阶段按文件所有权切卡（单卡 ≤150 改动点、≤20 分钟），同层内无共享文件的卡并发；派工书照 `brief-template.md`。
预期效果：target 里整树只剩一个 check 变体；改一个上下文只重编该 crate 及其上层的测试。

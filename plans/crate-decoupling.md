# crate 解耦：按概念重新划分 crate

- 状态：lead 设计，2026-11-01 用户批准。用户原话：「按照这个理念，你研究一下整个 crates/ 然后说说新的划分，我允许你重组 crate 进行适度重构，
  但是整体要更解耦合，更内聚，关注自己的核心」「mode trait依赖注入……可以，我觉得解耦合比较重要，逻辑结构 容易读就ok」。
- 本计划取代 `_ref/progress/ddd-architecture/design/target.md` 的两条：§2 的全序拓扑（改为 §2 的逐 crate 依赖），§3.3 的端口白名单
  （加入 §6 的 `WindowMode`、`ModeInput`、`ViewOutput`）。
- 普查（探索用，不作验收证据）：`_ref/progress/crate-decoupling/script/census.py`，输出 `evidence/census/`。进度与门禁结果见
  `_ref/progress/crate-decoupling/README.md`。
- 验收只认 Rust 工具链与真实二进制：`just typecheck`、`just lint`、`just test`、`just typecheck-probe`、`just resource-probe`、`just verify --full`。
  依赖方向由各 `Cargo.toml` 声明、rustc 保证。

## 1. 现状的问题

1. **“只能往下依赖”被当成“下面的都能用”**：从 mux 起是 16 层单链；8 条 `[dependencies]` 边只有测试在用
   （command→runtime/buffer/emulator/tty、format→tty、handlers→slots/buffer、app→slots）。
2. **横切关注点在中间层**：日志、`fatalx`、文本诊断在 platform，platform 又依赖 kernel，于是 language、config、queue、parser、buffer
   都依赖 OS 适配层；platform 还装着命令语言的 `command_words`、getopt、json、fnmatch、POSIX regex。
3. **kernel 是杂物间**：共享值与身份之外，有为破环压下来的领域数据（`client_flags`、`option_choices`、`target`、`sort`、`owners`、
   `pane_mode_facts`…）与全仓错误中心（各上下文错误枚举约 1600 行）。
4. **按技术层横切**：
   - 每个 mode 切在 `ui::mode::<m>`（状态、绘制）与 `interaction::mode::<m>`（命令）两处，因为 `ModeKind` 封闭枚举要求分派者认识全部 mode；
   - `soma-deadline::DeadlineKind` 列出所有领域的定时器，下层反过来依赖它；
   - mux 持有 IO 资源，emulator 依赖 runtime、process、buffer。

## 2. 目标划分

原则：一个 crate 一个概念，名字回答它为什么存在；划分从领域和要提供的功能出发，求高内聚、低耦合，不照搬现有文件或 C 的
文件划分（C 只用来核对行为与遗漏，2026-11-02 用户裁定）；每条 `soma-*` 依赖能说出用途；横切关注点是不含领域词的基础库；
领域只做数据步骤、返回效果数据；模型与资源靠 typed key 配对；一个用户可见功能完整地放在一个 crate，被下层回调处用 trait 注入，trait 定义在调用方。

| 层 | crate | 概念（对照 C） | 依赖 |
|---|---|---|---|
| 基础库 | text（改） | 保留原始字节的纯文本算法；收进 platform 的 `fnmatch`、`posix_regex` | — |
| | log（新） | 日志、`fatal`/`fatalx`、日志用的文本诊断（`log.c`；`text_diagnostics` 是 char 诊断钩子的日志实现） | char、error |
| | json（新） | tmux 的受限 JSON（`json.c`），自定义布局与 `display-message -J` 两个使用方 | error |
| | platform（改） | 只剩 OS 适配与 libc/BSD compat（getopt、glob、shell、pty、termios、account、`strerror`） | log |
| | error（新） | 用户可见错误的公共形状：`Error`、`Code`、消息渲染；收进 platform 的 `built_bytes`（`sink_bytes`） | text |
| | runtime（改） | 收进通用定时器表 `Deadlines<K>`，K 由组合根给出 | slots |
| | slots、time、terminfo、tmux-ipc、tmux-transport、resource-probe | 不变 | |
| 共享值 | id（新） | typed key 与公开 ID | slots |
| | char（新） | key 与 grid 共用的字符身份：packed 字符、字符表、带诊断钩子的 UTF-8 算法（kernel 的 `packed_char`、`utf8/`），以及 tmux.c 的对象名规则 `check_name`/`clean_name`。不并入 text：text 的约束是不持字符表等身份 | text |
| | colour（新） | 颜色值、调色板、X11 颜色名、theme（`colour.c`） | text |
| | cell（新） | 屏幕上的格子：位置、内容与样式（`style.c`、`attributes.c`、`grid_cell`） | colour、text |
| | key（新） | 按键码与名字、鼠标、按键事件（`key-string.c`） | id、char |
| | environ（新） | 环境变量集合（`environ.c`） | text |
| 命令语言 | language（改） | 收进 `number`、`target`、`command_words` | error、id、log |
| | parser、queue | 不变 | |
| 纯领域 | config（改） | 收进 `option_choices` | |
| | buffer | 不变 | |
| | grid（新） | scrollback 存储（`grid.c`、`grid-reader.c`） | cell |
| | emulator（改） | 屏幕、写屏、输入解析、按键编码；定时器、剪贴板、回复、进程事实以效果返回 | grid、config |
| | mux（改） | session/window/pane/布局；收进 `owners`；不持有 IO | config、emulator |
| IO 适配 | ~~process~~ | 拆成下面四个 crate（2026-11-02，LIA-598）：原 crate 把本进程角色、子进程启动、job 与 pane IO 混在一起 | — |
| | child（新） | 启动与收回子进程：shell 命令、PTY/管道 fork、exec 镜像、`WaitStatus`、给子进程发信号；对外 pid 是 `u32` | platform、environ |
| | proc（新） | 本进程的角色：daemon 化、信号表、进程标题、给自己或父进程发信号（`proc.c`） | platform、version |
| | job（新） | 后台 shell 命令的表、输出传输与完成报告（`job.c`）；只认 `JobId`，owner 归 command、启动环境归 server | child、id、runtime |
| | pane-process（新） | pane 背后程序的身份与退出状态，按 `PaneKey` 存放的纯数据；等待退出的命令、编辑器文件归 server | id、slots |
| | pane-io（新） | pane 的字节流：终端与 pipe 的 endpoint、多消费者入口缓冲的偏移、待发 resize（2026-11-02 从 pane-process 拆出，使程序事实不依赖 runtime） | runtime、resource-probe、platform、cell、id |
| | tty（改） | 外部终端的输出与按键解码；不依赖 mux、config | emulator、terminfo |
| | ~~file-transfer（新）~~ | 取消（2026-11-01）：`client_borrow` 持有 `ClientFileOwners`，file 模块又用 `client`、`client_borrow`、`client_view`，两者互相依赖；tmux 的 `file.c` 也直接操作 `struct client`。文件流是每个 client 的状态，留在 client | — |
| client | client（改） | server 侧 client 会话；收回 `client_flags`；文件传输移出 | |
| 查询与事件 | format（改） | 只做 `#{}` 展开与 job 缓存 | |
| | events、control | 去掉细边 | |
| 呈现 | ui（改） | 重绘、状态栏、prompt、菜单、表现状态、mode 框架（mode 栈、`ModeCtx`、`WindowMode`），收进 `format-draw.c`；不含具体 mode | |
| 应用服务 | server（改） | 用例编排、效果执行 | |
| 命令 | command、interaction（改） | interaction 只剩按键/鼠标路由、拖动、prompt 接受、pane 输入、`ModeInput` | |
| | spawn（新） | window/pane 的 spawn 与 respawn、editor（`spawn.c`） | command |
| mode | copy-mode（新） | copy/view mode 全部（`window-copy.c`） | ui、interaction |
| | choose-mode（新） | mode-tree 与其上的 tree/client/buffer/customize/switch | ui、interaction、spawn |
| | clock-mode（新） | `window-clock.c` | ui、interaction |
| | panes-mode（新） | display-panes | ui、interaction |
| 组合根 | handlers、app | app 绑定 mode 表、组合定时器种类、驱动循环 | |

D 阶段落地时对上表 emulator 一行的裁定（2026-11-01）：

- OSC 133 的提示符与命令标记是解析器写入的终端状态（C 里是 `window_pane` 的字段，由 `input.c` 写），归 emulator 的屏幕记录
  （`ShellMarks`），不作为进程事实以效果返回。
- 回复不以批末效果返回，而是写进 emulator 定义的端口 `ReplyOutput`，由 server 实现：回复还会在批外发出（请求完成、超时、
  取消、释放），端口保持它们与终端输出的同步次序。
- emulator → buffer 这条边保留：C 里 OSC 52 设置立即 `paste_add`，同一批里随后的 OSC 52 查询要能读到；延后到批末会改变行为。
- 回收队列同理：mux 定义端口 `DeferredFreeQueue`，app 实现（内部是 runtime 的 `DeferredFrees` 与 `PendingWork`）；
  `PendingWork` 由 `ClientBorrow` 携带。

`kernel` 与 `deadline` 删除。`client_flags`、`pane_mode_facts`、`sort`、`invalidation`、`deferred_free` 回所属 crate，下层改为接收调用方
传入的事实（C 阶段的落点见 §4.1）。错误枚举不下沉：见 §4.1 的裁定。

### 2.1 目标依赖树

`cargo tree` 的画法，只画结构边：每个 crate 只列不能经别的已列依赖到达的依赖（传递约简）；`(*)` 表示该 crate 已在上面展开。
crate 可以直接依赖一个已可到达、且确实用到的下层 crate，树里不画这类边。数据源是
`_ref/progress/crate-decoupling/script/target_tree.py` 的边表，改划分时先改边表再重新生成本节。

```text
soma
└── app
    └── handlers
        ├── copy-mode
        │   └── spawn
        │       └── interaction
        │           └── command
        │               └── server
        │                   ├── control
        │                   │   └── events
        │                   │       ├── format
        │                   │       │   ├── client
        │                   │       │   │   ├── mux
        │                   │       │   │   │   ├── emulator
        │                   │       │   │   │   │   ├── grid
        │                   │       │   │   │   │   │   ├── cell
        │                   │       │   │   │   │   │   │   └── colour
        │                   │       │   │   │   │   │   │       └── text
        │                   │       │   │   │   │   │   ├── char
        │                   │       │   │   │   │   │   │   └── text
        │                   │       │   │   │   │   │   └── log
        │                   │       │   │   │   │   │       ├── char (*)
        │                   │       │   │   │   │   │       └── error
        │                   │       │   │   │   │   │           └── text
        │                   │       │   │   │   │   ├── config
        │                   │       │   │   │   │   │   ├── language
        │                   │       │   │   │   │   │   │   ├── error (*)
        │                   │       │   │   │   │   │   │   ├── id
        │                   │       │   │   │   │   │   │   │   └── slots
        │                   │       │   │   │   │   │   │   └── log (*)
        │                   │       │   │   │   │   │   ├── key
        │                   │       │   │   │   │   │   │   ├── id (*)
        │                   │       │   │   │   │   │   │   └── char (*)
        │                   │       │   │   │   │   │   ├── cell (*)
        │                   │       │   │   │   │   │   ├── sort
        │                   │       │   │   │   │   │   ├── platform
        │                   │       │   │   │   │   │   │   └── log (*)
        │                   │       │   │   │   │   │   └── environ
        │                   │       │   │   │   │   │       └── text
        │                   │       │   │   │   │   ├── buffer
        │                   │       │   │   │   │   │   ├── log (*)
        │                   │       │   │   │   │   │   └── sort
        │                   │       │   │   │   │   ├── timer
        │                   │       │   │   │   │   └── version
        │                   │       │   │   │   └── json
        │                   │       │   │   │       └── error (*)
        │                   │       │   │   ├── tty
        │                   │       │   │   │   ├── emulator (*)
        │                   │       │   │   │   ├── terminfo
        │                   │       │   │   │   │   └── text
        │                   │       │   │   │   └── runtime
        │                   │       │   │   │       └── slots
        │                   │       │   │   ├── queue
        │                   │       │   │   │   ├── language (*)
        │                   │       │   │   │   └── key (*)
        │                   │       │   │   ├── job
        │                   │       │   │   │   ├── child
        │                   │       │   │   │   │   ├── platform (*)
        │                   │       │   │   │   │   └── environ (*)
        │                   │       │   │   │   ├── id (*)
        │                   │       │   │   │   └── runtime (*)
        │                   │       │   │   ├── pane-io
        │                   │       │   │   │   ├── resource-probe
        │                   │       │   │   │   │   └── runtime (*)
        │                   │       │   │   │   ├── platform (*)
        │                   │       │   │   │   ├── cell (*)
        │                   │       │   │   │   └── id (*)
        │                   │       │   │   ├── pane-process
        │                   │       │   │   │   └── id (*)
        │                   │       │   │   └── tmux-transport
        │                   │       │   │       ├── runtime (*)
        │                   │       │   │       └── tmux-ipc
        │                   │       │   └── time
        │                   │       │       └── text
        │                   │       └── parser
        │                   │           ├── language (*)
        │                   │           ├── platform (*)
        │                   │           └── environ (*)
        │                   └── ui
        │                       └── events (*)
        ├── choose-mode
        │   └── spawn (*)
        ├── clock-mode
        │   └── interaction (*)
        ├── panes-mode
        │   └── interaction (*)
        └── proc
            ├── platform (*)
            └── version
```

怎么读这棵树：

- 主干 app → handlers → mode → interaction → command → server → events → format → client 仍然很深。这是 tmux 用例编排本身的形状
  （命令调 server 用例，格式展开读 client），本计划不压平它，只去掉主干上不该有的细边。
- 解耦体现在主干之下：纯值与纯领域整块落在 client 以下，且不碰 IO。与现状相比，各 crate 传递依赖里去掉的部分
  （kernel、deadline 拆散后不计）：

| crate | 不再连带的依赖 |
|---|---|
| language | platform |
| emulator、mux | runtime、子进程与 pane 资源（child、job、pane-process、pane-io）、resource-probe |
| tty | mux、子进程与 pane 资源、resource-probe |

- 与最初的目标树相比，实测后保留的边：config、parser 用 platform（getopt、glob 等 compat）与 environ；emulator 用 buffer
  （OSC 52，见上方 D 阶段裁定）与 version；tty 用 runtime（输出与定时器的 IO 一侧）；queue 用 key。
- child、job、pane-io 与 tmux-transport 只出现在 client 的 IO 一侧，模型一侧（mux、emulator、grid、config）看不到它们；
  pane-process 是纯数据，不依赖 runtime；proc 只被组合根（handlers、app）使用。mux 现在仍依赖 runtime、pane-process 与
  pane-io（经过渡视图 `PaneCompanions` 联合借用），由 LIA-579 去掉。
- 四个 mode crate 是并列的叶子，互不依赖；ui、server、command、interaction 都不在它们下面出现具体 mode。

## 3. 阶段

| 阶段 | 内容 | 行为变化 |
|---|---|---|
| A1 | 8 条测试专用依赖改 `[dev-dependencies]`（2026-11-01 完成；只是过渡，T 阶段把 dev 边清零） | 无 |
| A2 | kernel 拆成 id、char、colour、cell、key、environ、error | 无，只改路径 |
| A3 | platform 拆出 log、json；fnmatch、posix_regex 并入 text；`built_bytes` 并入 error；`command_words` 并入 language；kernel 的 `name` 并入 char（2026-11-01 完成） | 无，只改路径 |
| B | 整体搬移：`emulator::grid` 与 `hyperlinks` → grid（2026-11-01 完成；`string_cells` 改收 `Hyperlinks` 而非 `Screen`，与 C 只用 `s->hyperlinks` 一致）；`format::draw::drawing` → `soma-ui::format_draw`（2026-11-01 完成；`width` 与共用的 `#` 转义扫描留在 format，展开的 `=` 截断要用）。`client::file` 不拆（见 §2 表） | 无 |
| B4 | `interaction::spawn` → spawn：放在 E 与 T2 之后。`spawn::editor` 的完成要经 E 的 `ModeInput::editor_done`；spawn 的测试依赖 interaction 的整套夹具，T2 之前搬只能复制夹具 | 无 |
| C | 领域归位：kernel 剩余领域数据回所属 crate，删除 kernel（2026-11-01 完成，见 §4.1） | 无，时序见证测试钉住 |
| D | 去 IO：解散 deadline；emulator 效果化；mux 不持有 IO；tty 去 mux/config | 无，时序见证测试钉住 |
| E | mode 纵切（§6） | 无 |
| T1 | 测试依赖的一、二类（§7）：改用已有工具或搬回所属 crate | 无 |
| T2 | 测试依赖的三类（§7）：分层拥有状态，夹具只建本层 | 无，drop 顺序见证测试钉住 |

每阶段末 `just verify --full`。执行顺序 A → B → C → D → E → T1 → T2 → B4；各阶段都改动大量相同的引用文件，由 lead 串行做。
T2 在 D 之后（D 会改动借用包的组成）；T1 的剩余边（command→runtime、server→terminfo/environ、format→tty、control→config/deadline、
client→language、interaction→time）随 E、T2 一起清。

## 4. A2：拆 kernel

| 新位置 | 来自 kernel |
|---|---|
| `soma-id` | `model_key`、`pane_id`、`mux_id`、`root_id`、`identity`、`queue_item`、`log_key` |
| `soma-colour` | `colour/`、`theme` |
| `soma-cell` | `geometry`、`cell`、`attributes`、`link`、`style`、`style_line`、`border` |
| `soma-key` | `key/`、`mouse`、`key_event` |
| `soma-environ` | `environment/` |
| `soma-error` | `error.rs`、`error/` 原样搬入；各领域枚举留在这里（见 §4.1） |
| `soma-char` | `packed_char`、`utf8/` |
| 暂留 kernel，C 阶段归位 | `client_flags`、`option_choices`、`target`、`sort`、`owners`、`pane_mode_facts`、`pane_buffer_offset`、`invalidation`、`deferred_free`、`format_marker`、`input_limit`、`version`、`name`、`number` |

单文件模块保持原名，只换 crate 前缀（`soma_kernel::cell::Cell` → `soma_cell::cell::Cell`）；原本整个就是一个目录的模块
（`colour/`、`key/`、`environment/`）展平到新 crate 根，避免 `soma_colour::colour::colour` 这类重复路径
（`soma_kernel::colour::colour::Colour` → `soma_colour::colour::Colour`）。`KEYC_NUSER` 随之从 `key/mod.rs` 移到 `key.rs`。
（2026-11-01 完成：ast-grep 改写约 1900 处路径，`just typecheck`、`just lint`、`just typecheck-probe`、新 crate 的 rustdoc 0 告警。）

### 4.1 C：kernel 剩余项的落点（2026-11-01 完成）

| 项 | 落点 | 说明 |
|---|---|---|
| `client_flags` | client | 下层改收单个事实：tty 收 `client_utf8: bool`；mux 的 `PaneClientFacts` 收 `focused: bool`；`client_ready` 改为 `Client::ready_for_output`（tty 因此不再依赖 mux） |
| `invalidation` | emulator（mux 也用） | `Window { flags }` 拆成语义变体：emulator 的标题变化用已有的 `WindowBorders`，mux 的滚动条重画用新增的 `WindowRedraw`（`server_redraw_window()`），不再携带 client flags |
| `deferred_free`、`pane_mode_facts`、`owners` | mux | `owners` 的 `PinnedOwners` 也被 client registry 使用，client 本就在 mux 之上 |
| `target`、`number` | language | |
| `option_choices`、`format_marker`、`input_limit` | config | emulator 因 `option_choices` 新增依赖 config（目标树里本已有此边） |
| `pane_buffer_offset` | process 的 `pane/` | 2026-11-02 随 process 拆分落到 pane-process |
| `sort` | 新 crate `soma-sort` | buffer、config、mux、client、ui 都用，且 buffer 不在 config 之上；对照 C 的 `sort.c` 独立成 crate |
| `version` | 新 crate `soma-version` | app、emulator、mux、process、format 都用，最低使用方 process 与 emulator 互不依赖；对照 C 的 `getversion()` |

错误枚举不下沉：`Code` 是 `#[xerror::code]` 的封闭枚举，必须在底层 `soma-error` 列出每个上下文的枚举；把枚举搬回各上下文会让
error 依赖它们，形成环。改为保留在 error，只把失去含义的 `KernelError` 改名 `ValueError`（`Code::Value`），只装共享值 crate 的规则。

## 5. 定时器（D 阶段）

2026-11-01 裁定：领域持纯数据表，arm 的 now 由调用方传入，app 独占唯一的 `Sleep`（替代原“下层返回布设效果”的设想：
后者要改写全部 arm 点，且同刻次序要另行携带；也替代过渡稿“runtime 的表各自持有 `Sleep`”）。

- `soma-timer` 只有数据：`TimerKind`、记录表 `Deadlines<K>`（arm、disarm、transfer、`remove_owner`、`is_armed`、revision
  cutoff、`peek_due`/`pop_due`、最早到期时刻 `next_due`）、角色共享的同刻次序分配器 `DispatchOrders`，以及 `TimerTable<K>`/
  `Timers<'a, K>`。不持有 `Sleep`，不读时钟，arm 不需要 Tokio runtime。
- 各领域定义自己的种类与 owner，并拥有自己的表：

  | 表 | 种类 |
  |---|---|
  | emulator | `InputGround`、`InputRequest`（owner：parser）；`PaneSynchronizedOutput`（owner：pane） |
  | mux | `SessionLock`；`WindowSilenceAlert`、`WindowName`；`PaneScrollbar`；`AlertsDispatch`（角色） |
  | tty | `TtyTimer::{Key, Start, Clipboard, Block}`（owner：终端资源的一个 epoch；2026-11-01 已迁出） |
  | client | `ClientKeyRepeat`、`ClientClick`、`ClientExit`、`ClientStatus`、`ClientMessage`、`ClientFormatCycle` |
  | events | `MonitorSubscriptions` |
  | ui | `WindowOffset`；mode 实例的 `DisplayPanes`、`WindowClock`、`CopyDrag`、`CopyRefresh` |
  | command | `RunShell` |
  | server | `ServerTidy`、`Redraw`、`PaneResize` |

- app 的 driver 持有唯一的 `Sleep`，等待所有表里最早的 `next_due`；每轮对各表取同一时刻的 revision cutoff，再反复从所有表里取
  `(到期时刻, 次序)` 最小者派发。时序不变的依据：现表按 `(到期时刻, 次序)` 取最早，次序全局唯一；各表共用一个
  `DispatchOrders`，合并后的派发顺序与单表相同。owner 退役时由编排方逐表 `remove_owner`。
- now 由调用方传入：app 每轮采样单调时钟放进 `TurnClock`，领域从它算到期时刻，不自己读时钟（tmux 经 libevent 的
  `evtimer_add` 也按事件循环缓存的时刻计算）。
- 步骤：
  - 纯数据表与唯一 `Sleep`：建 `soma-timer`，runtime 删除定时器表，`Sleep` 移到 app 的 driver（2026-11-01 完成）。
    过渡期 `soma-timer` 的时间类型仍是 `tokio::time::Instant`（只用类型，不用 runtime）。
  - 领域自建表：按层逐个领域建自己的表，app 的合并改为遍历表列表，删除 `soma-deadline`（2026-11-01 完成）。
    `DispatchOrders` 放在 app 的 `CoreState`，由 `MuxBorrow::ranks()` 借给各领域；server 的 tidy、redraw 的次序首次使用时分配，
    之后一直沿用（对应 C 里各自唯一的静态 event）。
  - 调用方传入 now：arm 的 now 来自 `TurnClock`，时间类型改为 `std::time::Instant`，`soma-timer` 不再依赖 tokio
    （2026-11-01 完成）。driver 在角色启动、每次醒来和每轮派发定时器前采样单调时刻，存进 `soma-timer` 的 `TurnTime`，
    由 `MuxBorrow` 携带，`Timers::now()` 把它交给布设方；与 Tokio `Instant` 的换算只在 driver 的 `Sleep` 处。墙钟秒数
    （`current_time`）仍是 runtime 的 `TurnClock`，由 `ClientBorrow` 携带，mux 不依赖它。

## 6. mode 的 trait 依赖注入（E 阶段）

C 的 `struct window_mode` 是静态 vtable，`window_mode_entry` 存 vtable 指针加 `void *data`。照此分成静态行为对象与实例状态；
行为接口按调用方所在层拆成两个 trait，各自定义在调用方 crate：

| trait | 定义在 | 调用方 | 方法 |
|---|---|---|---|
| `WindowMode` | ui | ui、server、format（经 `PanePresentationAccess`） | `name`、`flags`、`free`、`resize`、`update`、`style_changed`、`key_table`、`formats`、`text_at`、`scroll_position`（后几项默认空） |
| `ModeInput` | interaction | 按键分派、`send-keys -X`、mode 进入、定时器到期、editor/prompt 完成 | `init`、`key`、`command`、`deadline`、`editor_done`，都带 `CommandBorrow` |
| `ViewOutput` | ui | server、command 输出命令结果 | `enter`、`add`（C `window_copy_add`） |

- 每个 mode crate 定义零大小类型（`CopyMode`、`ViewMode`…）实现两个 trait，导出 `static`；状态、绘制、命令同在一个 crate。
- `WindowModeEntry` 存 `&'static dyn WindowMode`，身份按 mode 名比较。
- `ModeInput` 的查找沿用 `Executor` 的注入：app 绑定静态 mode 表，经 `CommandBorrow` 传入，interaction 按 mode 名取输入侧。
- 行为对象是 `&'static` 零大小值，回调不借用 entry 存储，保持可重入与 `dispatch_depth` 延迟回收；实例状态仍是 `ModeState`。
- 下层点名具体 mode 的五处：
  - `window_copy_add` 改走 `ViewOutput`；
  - app driver 的 mode 定时器改走 `ModeInput::deadline`；
  - editor 与 prompt 续接只记 `ModeId`，完成时经 `ModeInput::editor_done` 交回 mode；
  - format 读 copy 数据改走 `WindowMode::text_at`/`scroll_position`。

## 7. 测试依赖解耦（T 阶段）

规则：测试只用本 crate 与它的 `[dependencies]`；`[dev-dependencies]` 里的 soma crate 只允许测试工具 `soma-test-harness`，
以及 `soma-slots`（typed key 只由 `SlotMap` 签发，测试要一个“任意 key”时只能从它铸造）。
用户原话：「测试使用的依赖已移到 [dev-dependencies], 这种最好也给我解耦合掉」。

现状（2026-11-01 普查）：除 test-harness 外有 17 个 crate 共约 40 条 soma dev 边，按原因分三类。

### 7.1 一类：测试自造了已有工具或本 crate 已有的东西

| 边 | 用途 | 改为 |
|---|---|---|
| command→runtime | `runtime_startup` 建 current-thread runtime | `soma_test_harness` 的测试运行时 |
| app/config/deadline/queue/handlers→slots | 用 `SlotMap` 铸造任意 typed key | 保留（规则例外）；本 crate 已有拥有该 key 的 registry 时改用它 |
| client→language | 测试里构造 `CmdList` | 经 client 自己的 API 构造输入，或改用 queue/language 已是正常依赖的路径 |
| server→terminfo | 测试里调 `tparm` 算期望字节 | 期望值写成字面量（测试 oracle 不调被测路径的下层实现） |

### 7.2 二类：测试断言的是别的 crate 的规则

| 边 | 改为 |
|---|---|
| format→tty（`TtyFlags`、`TermFlags`、`tty_parse_features` 设置 client 终端状态） | 经 client 的公开 API（identify 流程）建立终端状态；测 feature 解析本身的用例搬回 tty |
| control→config、control→deadline（`control_clients.rs` 测试） | 用 control 自己的借用包建立选项与定时器状态；断言定时器种类的部分在 D 阶段随定时器归属回到 control 自己 |
| interaction→time（`mode/clock.rs`） | 随 clock mode 搬进 clock-mode crate，那里 time 是正常依赖 |

### 7.3 三类：夹具重新拼装整个根状态

- 现状：control、events、format、ui、server、command、interaction、handlers 各有一份 400–1700 行的 `test_fixtures.rs`（合计约 9000 行），
  各自重新拼一个缩小版 `CoreState`：paste store、配置、按键表、定时器、emulator、pane 屏幕、进程、job、tty、peer、time locale…
  原因是借用包逐层嵌套（`FormatBorrow` → `ClientBorrow` → `MuxBorrow` → …），而状态的拥有是 app 里一个扁平的 `CoreState`：
  要构造本层借用包，就得亲手构造整条下层链上的每个存储，于是要点名每个下层 crate 的类型。dev 边与九份几乎相同的夹具是同一个根因。
- 设计：**拥有与借用同构**。每个定义借用包的 crate（mux、client、format、ui、server、command…）同时定义拥有型的 `XStores`：
  - 持有本层自己的存储加下一层的 `YStores`，`fn borrow(&self) -> XBorrow<'_>`；
  - `XStores::new(XStoresInit)` 是生产构造，app 也用它；`Init` 只收普通值（宽度表、时间、socket 路径等）。
  - 测试只构造本层的 `XStores`，只点名直接依赖的类型；九份夹具缩成每层一份只建本层的薄夹具。
- drop 顺序：现在 `CoreState` 的字段顺序钉住了跨上下文交错的释放顺序（`core.rs` 注释：进程与 IO 先于模型；端点关闭 → mode 状态 →
  prompt 捕获 → parser 实体；monitor → 延迟请求 → 文件 owner → job 缓存 → 定时器 → parser 实体 → 延迟回收…）。分层拥有后不再靠字段顺序，
  改为 app 一处显式的 shutdown 序列，按同样的顺序逐段释放（各 `XStores` 提供按段释放的步骤）。动工前先把 `core.rs` 的每条顺序注释
  对上一条现有的 drop 顺序见证测试，缺的先补，见证测试期望值全程不变。
- 依赖 D：D 会改变借用包的组成（mux 不再持 IO、emulator 不再持定时器），T2 在 D 之后做，避免同一批借用包改两次。

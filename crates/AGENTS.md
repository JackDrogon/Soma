# crates/AGENTS.md

`crates/` 装全部 Rust 实现，每个上下文一个 crate。本文件只讲 crate 怎么分层、一个 crate 长什么样；编码规则见
[根指南](../AGENTS.md)第 4 节，开发方法、迁移边界与资源约束见[开发指南](../docs/devguide.md)，各 crate 内部的文件
布局看该 crate 自己的 `AGENTS.md`。

## 1. crate 地图

依赖只能指向同层或更低层，由各 `Cargo.toml` 声明、编译器强制。

| 层 | crate | 职责 |
| -- | ----- | ---- |
| 组合根 | `soma-app` | 入口、client/server 进程角色、driver 与根状态 `CoreState`、server 侧每连接的入站协议分发 |
| 命令 | `soma-handlers` | 各命令的 handler 与把它们装进队列的执行表 |
| | `soma-interaction` | 交互控制器：按键与鼠标路由、mode、prompt、spawn |
| | `soma-command` | 命令执行核心：队列、目标查找、解析驱动、配置加载、稍后完成的工作 |
| 应用服务 | `soma-server` | server 级用例：生命周期编排、ACL、socket、选项传播 |
| | `soma-ui` | 窗口模式与状态栏 |
| | `soma-control` | control mode |
| | `soma-events` | hook 与通知事件 |
| | `soma-format` | 格式展开 |
| 模型 | `soma-client` | server 侧 client 会话与文件传输 |
| | `soma-tty` | 终端输出 |
| | `soma-mux` | session、window、pane 与布局 |
| | `soma-pane-io` | pane 的字节流：终端与 pipe-pane 的资源句柄、入口缓冲里各消费者的偏移、待发的尺寸变化 |
| | `soma-pane-process` | pane 背后的程序：身份与退出状态（纯数据，不依赖 runtime） |
| | `soma-emulator` | 终端输入解析与屏幕 |
| | `soma-grid` | grid 存储、历史与超链接仓库 |
| 数据与语言 | `soma-queue` | 命令队列的状态机数据 |
| | `soma-parser` | 命令解析机器 |
| | `soma-config` | 选项、按键表与 `codepoint-widths` |
| | `soma-language` | 纯命令语言：参数、命令规格与身份、命令树 |
| | `soma-job` | 后台 shell 命令：job 表、输出传输与背压、结束报告 |
| | `soma-buffer` | paste buffer |
| 共享值 | `soma-sort` | 排序选择器、比较值与 glibc 一致的稳定排序 |
| | `soma-version` | 固定的上游版本字节 |
| | `soma-cell` | 屏幕上的格子：位置、内容与样式 |
| | `soma-colour` | 颜色值、调色板与 theme |
| | `soma-key` | 按键码与名字、鼠标、按键事件 |
| | `soma-char` | key 与 grid 共用的字符身份与 UTF-8 算法 |
| | `soma-environ` | 环境变量集合 |
| | `soma-id` | typed key 与公开 ID |
| | `soma-error` | 用户可见错误与固定措辞 |
| | `soma-log` | 进程日志、fatal 与日志用的文本诊断 |
| | `soma-json` | tmux 读写的受限 JSON |
| | `soma-platform` | OS 适配与 BSD compat |
| | `soma-child` | 子进程：fork 前准备、在终端/socket/pipe 上启动、回收与发信号；pid 一律 `u32` |
| | `soma-proc` | 本进程的角色：启动与 daemon、信号处置、进程标题与日志开关 |
| 基础库（不含领域词） | `soma-runtime` | Tokio 与 OS 的适配：描述符流与监听、信号唤醒、current-thread runtime |
| | `soma-turn` | 回合工具与任务调度：回合时钟、待处理工作的 fence 与唤醒、分批队列、safe point 回收、按阶段调度的任务、作用域与条件 |
| | `soma-resource` | IO 资源：句柄与引用、资源表、读写、控制、接受与关闭操作、通用的读写循环 |
| | `soma-timer` | 定时器的纯数据记录表与同刻次序；等待由 app 的 driver 统一做 |
| | `soma-tmux-transport` | tmux 私有协议的传输，只有两端依赖 |
| | `soma-tmux-ipc` | tmux 私有协议的无状态规则 |
| | `soma-terminfo` | terminfo 查找与参数展开 |
| | `soma-slots` | 代际 slot 存储与它的 key |
| | `soma-text`、`soma-time` | 纯文本工具；日历转换与 strftime |
| | `soma-resource-probe` | 内部资源探针：存活见证、资源 census 与诊断记录（普通构建是空孪生） |
| | `soma-usdt` | 给外部 tracer 的 USDT 探针 |
| 开发依赖 | `soma-test-harness` | 测试进程工具，只作 `dev-dependencies` |

## 2. 一个 crate 的形状

```text
crates/soma-<ctx>/
├── Cargo.toml        # 依赖边：新增一条 soma-* 依赖是结构决定
├── AGENTS.md         # 文件布局与局部约束（给在这里改代码的人与 agent）
├── README.md         # 只有可独立使用的基础库才有：它是什么、公开接口、怎么用、怎么测（给使用者）
└── src/
    ├── lib.rs        # crate 根：只放 crate 文档、所需 #![feature] 与模块声明
    ├── <module>/mod.rs   # 子目录根：同样只声明子模块
    ├── <item>.rs     # 一个文件一个主要类型，文件以它命名；文件末尾是本文件的 #[cfg(test)] mod tests
    └── test_fixtures.rs  # 私有的 #[cfg(test)] 夹具，只供本 crate 测试使用
```

- 项只在被别的 crate 的生产代码使用时才 `pub`，路径上的 `mod` 随之 `pub`；宏展开要点名的项和宏生成的项一律 `pub`。
- cfg 孪生项（resource-probe 记录版与普通空版）的可见性与签名必须一致；改了 probe 门控的代码，`just typecheck-probe` 也要过。

## 3. IO 与 fd

- 领域、应用服务、命令与前端 crate 只经 `soma-resource` 做 IO，`[dependencies]` 不列 `soma-runtime` 或 `tokio`（测试可作 dev-dependency）；单次等待使用 `soma_turn::completion`。
- fd 上的系统调用与 Tokio 登记只在 `soma-runtime`。
- 不经资源表的同步 IO 只限[资源层设计](../docs/resource-layer-design.md)第 14 节登记的类别。
- 两个 `.await` 之间是原子的：借用（`RefCell`、资源表）不跨 `.await`。

## 4. 测试的位置

- 单元测试与被测代码同文件，在被测代码所在 crate 的 lib 测试目标里运行，只能用本 crate 与它的依赖
  （[测试归位设计](../docs/test-placement-design.md)）。断言上层用例效果的测试放在定义该用例的上层 crate。
- 测试进程工具都在 `soma-test-harness`：仓库根、测试用 current-thread 运行时、子进程或沙箱里单独重跑一个测试、
  fork 子进程与信号屏蔽、分配计数与 fork 后分配陷阱。用到后两者的测试二进制要在 crate 根声明
  `#[global_allocator] static …: soma_test_harness::ForkAwareTestAllocator`，否则直接失败。
  测试的运行时、休眠与超时都经 `soma-test-harness`；测试只在流替身实现 IO trait 时直接命名 `tokio`。
- 并行编辑时只对自己拥有的文件运行 `rustfmt --edition 2024 <文件>`；全仓 `just fmt` 由主线程在没有并行编辑时执行。

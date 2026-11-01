# 固定 C 参考契约

本文说明 terminfo 与 libevent 的固定 C 参考 suite 及其 fixture；运行命令见 [tests/README.md](../tests/README.md#固定-c-参考)。

这些工具采集固定参考实现的 native 行为，供 Rust 实现逐项对照；参考 trace 本身不是对 Rust 实现的验收。
Soma debug/release 二进制不链接 ncurses/libtinfo 或 libevent，也不保留它们的专用 RUNPATH；普通产品构建
和测试不依赖这些 headers/runtime，但仍需能读取外部 terminfo 数据。

## terminfo 与真实 PTY

`tests/runtime/check-terminfo-contracts.sh` 只在 bwrap 内使用固定 ncurses `6.6` 编译
`tests/fixtures/terminfo_expansion.c`；两次输出必须一致且匹配 `terminfo-expansion.expected`。
46 个刺激覆盖五种签名、类型/数量错误、状态、条件、格式化、原始字节及 native 容错规则。
`--observe` 只采集，不更新 golden；ncurses headers/runtime 只是参考工具的前提。

产品的 `tests/terminfo.rs` 自动发现并运行真实 PTY 回归，亦可单独调用 `tests/e2e/terminfo.sh`。
它先复制只读 binary，使用预编译 fixture，无需运行 tic；运行时最多 90 秒，产物位于
`_ref/tmp/soma-terminfo-*`。覆盖私有数据库优先级、双 client 能力快照、features/overrides、实际光标/sync
序列与精确错误。

预编译 `.hex` fixture 来自 `tests/fixtures/terminfo-lookup.ti`，以固定 `tic -x` 生成；zlib/hex 只是
fixture 封装，不是产品数据库格式。固定 Linux ncurses 不搜索 hex-only 目录，不混入其他平台的路径策略。

默认还运行 `inline`、`nonutf8`、`secure-env` 三个 case，可重复指定 `--case` 单独复现。
`terminfo-quickdump.txt` 是固定 `infocmp -Q2` 生成的 URL-safe Base64。非 UTF-8 case 只等长改名称区，
检查原始 TERM/alias 字节与能力区未变；同一 case 把未使用的扩展 capability 名改为非 UTF-8，确认其余能力仍能加载。

`secure-env` 用 system `cc` 在私有目录编译 test-only preload shim，编译上限 10 秒，只覆盖受控 client
的 getauxval 返回值。不设 setuid、不提权，不把注入实验当作真实 secure-execution 验证；产品及普通数据
加载不依赖该 shim。

## libevent native suites

四个互斥 suite 复用 `tests/runtime/check-libevent-contracts.sh`、固定 Cellar `2.1.13`
headers/runtime 与版本断言（`2.1.13-stable`）：

| suite | 内容 |
| --- | --- |
| 默认 | 109 行 native 合约 trace |
| `--reactor-suite` | 126 行事件 suite |
| `--buffer-suite` | 纯 byte-buffer suite，11 个逐进程 case |
| `--signal-suite` | 47 行混合信号 trace，5 个逐进程 case |

runner 在 bwrap 私有环境中以 `-Werror` 编译 `tests/fixtures/*_contract.c`，每个 case 最多 5 秒，
整体最多 90 秒。两次独立 trace 必须相同，normal mode 还须逐字节匹配对应 golden。`--observe` 只用于
首次采集新 native baseline，不写 golden；用唯一 `--run-root` 保存 `evidence/observed.trace`，
人工核对后再创建 fixture，然后通过 normal mode 验证。

### byte-buffer 边界

覆盖 empty/zero/binary append 与长度、pullup、clamped/full drain、五种 EOL 的原分块 stimuli、
连续 CR/LF、嵌入 NUL/非法 UTF-8、空行 C malloc/free 所有权、无行与非法 EOL、readln/append allocation
failure 后的数据保留与后续成功，以及 fresh empty buffer 的 zero-length append allocation failure。
allocation hooks 只存在于对应私有 probe 进程。

不覆盖 fd read/write、bufferevent、buffer move、printf、registry/handle 或 readiness；这个 suite
不构成 Rust 实现验收。

### signal 边界

覆盖角色信号集合的混合派发顺序、已完成 handler 交付计数与 POSIX 屏蔽期间合并的区别，以及 callback
内 del/rearm/free 对旧批次剩余回调的取消。每个 probe 只向自身发送已安装 handler 的信号，固定使用
`poll` 后端；`SIGCHLD` 只参与一次相对排序观察，不据此改为计数处理。

不覆盖同 signum 多 watcher、计数竞争/溢出、在途 handler teardown 或完整 bootstrap。Rust 侧对应行为
由 `crates/soma-runtime/src/signal.rs` 的 `mod tests` 验证，不由 native 对照代表。
